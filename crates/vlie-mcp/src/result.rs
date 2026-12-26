// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::io::{self, Write};

use serde_json::{Value, json};

use crate::protocol::complete;
use crate::{EvalItem, EvalOutcome};

pub(crate) fn bounded(mut outcome: EvalOutcome, limit: usize, modern: bool) -> Value {
    let Some(mut evaluation) = outcome.evaluation.take() else {
        return bounded_items(outcome, limit, modern);
    };
    let result_text = match outcome.items.first() {
        Some(EvalItem::Result(text)) => Some(text.clone()),
        _ => None,
    };
    let mut result = bounded_items(outcome.clone(), limit, modern);
    if result["isError"] == true && !outcome.is_error {
        // A whole script value or mandatory provenance could not fit even
        // without the transaction fields. Preserve that transport error.
        evaluation["ok"] = json!(false);
        evaluation["stats"]["result_bytes"] = json!(evaluation["result"].to_string().len());
        evaluation["stats"]["max_output_bytes"] = json!(limit);
        evaluation["result"] = Value::Null;
        evaluation["tx"]["error"] = result["content"][0]["text"].clone();
        evaluation["truncated"] = json!(true);
        outcome.is_error = true;
    }
    let minimal = bound_evaluation(evaluation.clone(), 0).to_string().len();
    let mut without_diff = evaluation.clone();
    without_diff["tx"]["diff"] = json!("");
    let reserve = without_diff
        .to_string()
        .len()
        .min(limit.saturating_sub(shell(outcome.is_error, modern).to_string().len()));
    let mut omitted_content = false;
    if reserve > limit.saturating_sub(result.to_string().len()) {
        let item_limit = limit.saturating_sub(reserve.max(minimal));
        if item_limit >= crate::MIN_OUTPUT_BYTES {
            // The structured value is kept whole. Its duplicate text can
            // yield space to diagnostics, provenance and the diff.
            if result_text.is_some() && !outcome.is_error {
                outcome.items.remove(0);
                omitted_content = true;
            }
            result = bounded_items(outcome, item_limit, modern);
        } else {
            omitted_content = !outcome.items.is_empty();
            result = shell(outcome.is_error, modern);
            if let Some(records) = outcome.text_sources {
                let block = text_block(records);
                if reserved(&block) + result.to_string().len() + minimal <= limit {
                    result["content"] = json!([block]);
                } else {
                    evaluation["ok"] = json!(false);
                    evaluation["tx"]["error"] = json!("text sources exceed max_output_bytes");
                    result["isError"] = json!(true);
                }
            }
        }
    }
    let room = limit.saturating_sub(result.to_string().len());
    let mut evaluation = bound_evaluation(evaluation, room);
    if omitted_content || result["truncated"] == true {
        evaluation["truncated"] = json!(true);
    }
    if evaluation["ok"] == false {
        result["isError"] = json!(true);
    }
    if let Some(fields) = evaluation.as_object() {
        for (key, value) in fields {
            result["structuredContent"][key] = value.clone();
        }
    }
    // Text-only clients can read the same JSON object as the CLI when
    // both representations fit. Keep the structured transaction whole.
    if evaluation["tx"]["status"] != "read_only"
        && let Some(text) = result_text
    {
        let mut candidate = result.clone();
        if let Some(content) = candidate["content"].as_array_mut() {
            let block = text_block(format!("{evaluation}\n"));
            if content
                .first()
                .is_some_and(|first| first["text"].as_str() == Some(text.as_str()))
            {
                content[0] = block;
            } else {
                content.insert(0, block);
            }
        }
        if candidate.to_string().len() <= limit {
            result = candidate;
        }
    }
    result
}

/// Bound the shared evaluation object by its encoded byte length. Keep the
/// transaction status and counts even when a result or diff must be cut.
pub fn bound_evaluation(mut value: Value, limit: usize) -> Value {
    if value.to_string().len() <= limit {
        return value;
    }
    value["truncated"] = json!(true);
    let diff = value["tx"]["diff"].as_str().unwrap_or_default().to_owned();
    value["tx"]["diff"] = json!("");
    if value.to_string().len() > limit && !value["result"].is_null() {
        let size = value["result"].to_string().len();
        value["result"] = Value::Null;
        value["ok"] = json!(false);
        value["stats"]["result_bytes"] = json!(size);
        value["stats"]["max_output_bytes"] = json!(limit);
        if value["tx"]["error"].is_null() {
            value["tx"]["error"] = json!(format!(
                "the result takes {size} bytes, over the {limit} byte output bound"
            ));
        }
    }
    if value.to_string().len() > limit {
        while value.to_string().len() > limit
            && value
                .get_mut("tx")
                .and_then(|tx| tx.get_mut("diagnostics_delta"))
                .and_then(|delta| delta.get_mut("introduced"))
                .and_then(Value::as_array_mut)
                .and_then(Vec::pop)
                .is_some()
        {}
    }
    if value.to_string().len() > limit
        && let Some(tx) = value["tx"].as_object_mut()
    {
        tx.remove("error");
    }
    if value.to_string().len() > limit
        && let Some(stats) = value["stats"].as_object_mut()
    {
        stats.remove("max_output_bytes");
    }
    let budget = limit.saturating_sub(value.to_string().len());
    let end = encoded_prefix(&diff, budget);
    value["tx"]["diff"] = json!(&diff[..end]);
    value
}

fn bounded_items(outcome: EvalOutcome, limit: usize, modern: bool) -> Value {
    let mut outcome = whole_result(outcome, limit, modern);
    let sources = outcome.text_sources.take().map(text_block);
    let mut result = shell(outcome.is_error, modern);
    let base = result.to_string().len();
    // Held back from the items, so truncation never reaches it.
    let mut size = base + sources.as_ref().map_or(0, reserved);
    let mut items = outcome.items.into_iter();
    let mut kept = Vec::new();
    let mut content = Vec::new();
    let mut diagnostics = Vec::new();
    let mut omissions = Omissions::default();
    let mut first_omitted_text = None;

    for item in items.by_ref() {
        let (text, diagnostic) = match item {
            EvalItem::Result(text) | EvalItem::Text(text) => (text, None),
            EvalItem::Diagnostic { object, text } => (text, Some(object)),
        };
        let block = text_block(text);
        let block_size = encoded_size(&block, limit) + usize::from(!content.is_empty());
        let diagnostic_size = diagnostic.as_ref().map_or(0, |object| {
            encoded_size(object, limit) + usize::from(!diagnostics.is_empty())
        });
        let item_size = block_size + diagnostic_size;
        if size + item_size > limit {
            omissions.record(diagnostic.as_ref());
            if diagnostic.is_none() {
                first_omitted_text = Some(block);
            }
            break;
        }
        size += item_size;
        kept.push((item_size, diagnostic.is_some()));
        content.push(block);
        diagnostics.extend(diagnostic);
    }
    for item in items {
        omissions.record(match &item {
            EvalItem::Result(_) | EvalItem::Text(_) => None,
            EvalItem::Diagnostic { object, .. } => Some(object),
        });
    }

    if omissions.count > 0 {
        loop {
            let mut summary =
                json!({"omittedResults":omissions.count,"omittedFiles":omissions.files.len()});
            if size + summary_size(&summary) <= limit {
                if let Some(block) = first_omitted_text {
                    summary["partialResults"] = json!(1);
                    let budget = limit.saturating_sub(
                        size + summary_size(&summary) + usize::from(!content.is_empty()),
                    );
                    if let Some(prefix) = clip_text(&block, budget) {
                        content.push(prefix);
                    } else if let Some(summary) = summary.as_object_mut() {
                        summary.remove("partialResults");
                    }
                }
                result["truncated"] = json!(true);
                result["summary"] = summary;
                break;
            }
            // The minimum accepted limit fits the result shell and summary,
            // even with two maximum-width counts.
            let Some((item_size, has_diagnostic)) = kept.pop() else {
                break;
            };
            let block = content.pop();
            let diagnostic = if has_diagnostic {
                diagnostics.pop()
            } else {
                None
            };
            first_omitted_text = if has_diagnostic { None } else { block };
            omissions.record(diagnostic.as_ref());
            size -= item_size;
        }
    }
    content.extend(sources);
    result["content"] = Value::Array(content);
    result["structuredContent"]["diagnostics"] = Value::Array(diagnostics);
    result
}

fn shell(is_error: bool, modern: bool) -> Value {
    complete(
        json!({"content":[],"structuredContent":{"diagnostics":[]},"isError":is_error}),
        modern,
    )
}

/// `outcome`, or an error that names the size of a script's result, or of the
/// text sources, that doesn't fit `limit` whole.
fn whole_result(outcome: EvalOutcome, limit: usize, modern: bool) -> EvalOutcome {
    let mut room = limit.saturating_sub(shell(outcome.is_error, modern).to_string().len());
    if let Some(records) = &outcome.text_sources {
        let size = reserved(&text_block(records.clone()));
        // The summary of what was omitted has to fit beside them.
        let summary = json!({"omittedResults":usize::MAX,"omittedFiles":usize::MAX});
        if size + summary_size(&summary) > room {
            return EvalOutcome::error(format!(
                "the text sources of the unsaved files take {size} bytes, more than \
                 max_output_bytes leaves"
            ));
        }
        room -= size;
    }
    let oversized = outcome.items.iter().find_map(|item| match item {
        EvalItem::Result(text) => {
            let size = text_block(text.clone()).to_string().len();
            (size > room).then_some(size)
        }
        EvalItem::Text(_) | EvalItem::Diagnostic { .. } => None,
    });
    match oversized {
        Some(size) => EvalOutcome::error(format!(
            "the result takes {size} bytes, over the {room} that max_output_bytes leaves"
        )),
        None => outcome,
    }
}

/// The bytes a last content block takes, with the comma before it.
fn reserved(block: &Value) -> usize {
    block.to_string().len() + 1
}

fn text_block(text: String) -> Value {
    let mut block = json!({"type":"text"});
    block["text"] = Value::String(text);
    block
}

fn summary_size(summary: &Value) -> usize {
    // Includes both field names and the commas that precede them.
    ",\"truncated\":true,\"summary\":".len() + summary.to_string().len()
}

fn clip_text(block: &Value, budget: usize) -> Option<Value> {
    let text = block["text"].as_str()?;
    let remaining = budget.checked_sub(text_block(String::new()).to_string().len())?;
    let end = encoded_prefix(text, remaining);
    (end > 0 && end < text.len()).then(|| text_block(text[..end].to_owned()))
}

/// The byte offset of the longest prefix fitting the JSON string budget.
fn encoded_prefix(text: &str, mut remaining: usize) -> usize {
    let mut end = 0;
    for ch in text.chars() {
        // serde_json writes these short escapes and uses \u00XX for the other
        // C0 controls. Other characters keep their UTF-8 bytes.
        let width = match ch {
            '"' | '\\' | '\u{8}' | '\t' | '\n' | '\u{c}' | '\r' => 2,
            '\0'..='\u{1f}' => 6,
            _ => ch.len_utf8(),
        };
        let Some(left) = remaining.checked_sub(width) else {
            break;
        };
        remaining = left;
        end += ch.len_utf8();
    }
    end
}

#[derive(Default)]
struct Omissions {
    count: usize,
    files: BTreeSet<String>,
}

impl Omissions {
    fn record(&mut self, diagnostic: Option<&Value>) {
        self.count += 1;
        if let Some(file) = diagnostic.and_then(|object| object["file"].as_str())
            && !self.files.contains(file)
        {
            self.files.insert(file.to_owned());
        }
    }
}

/// Measure the encoded bytes without allocating a temporary frame or walking
/// past the budget for a single oversized item.
fn encoded_size(value: &Value, limit: usize) -> usize {
    struct Counter(usize);

    impl Write for Counter {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0 = self
                .0
                .checked_sub(bytes.len())
                .ok_or(io::ErrorKind::WriteZero)?;
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let mut counter = Counter(limit);
    if serde_json::to_writer(&mut counter, value).is_err() {
        limit + 1
    } else {
        limit - counter.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transaction_result_keeps_status_under_the_byte_limit() {
        let diff = "-old\n+élan\n".repeat(1000);
        let evaluation = json!({"ok":true,"result":42,"tx":{"status":"dry_run","files_changed":2,"diff":diff},"truncated":false,"stats":{"diff_bytes":diff.len()}});
        for limit in [256, 400, 512] {
            let outcome = EvalOutcome::success(vec![EvalItem::Result("42\n".into())])
                .with_evaluation(evaluation.clone());
            let bounded = bounded(outcome, limit, true);
            let result = &bounded["structuredContent"];
            assert_eq!(result["tx"]["status"], "dry_run");
            assert_eq!(result["tx"]["files_changed"], 2);
            assert_eq!(result["stats"]["diff_bytes"], diff.len());
            assert_eq!(result["truncated"], true);
            assert!(diff.starts_with(result["tx"]["diff"].as_str().unwrap()));
            assert!(bounded.to_string().len() <= limit, "{bounded}");
        }
    }

    #[test]
    fn transaction_result_reports_an_oversized_value_as_an_error() {
        let value = json!("x".repeat(1000));
        let evaluation = json!({"ok":true,"result":value,"tx":{"status":"read_only","files_changed":0,"diff":""},"truncated":false,"stats":{"diff_bytes":0}});
        for limit in [256, 400, 512] {
            let outcome = EvalOutcome::success(vec![EvalItem::Result(format!("{value}\n"))])
                .with_evaluation(evaluation.clone());
            let answer = bounded(outcome, limit, true);
            let result = &answer["structuredContent"];
            assert_eq!(answer["isError"], true, "{answer}");
            assert_eq!(result["ok"], false, "{answer}");
            assert!(result["result"].is_null());
            assert_eq!(result["tx"]["status"], "read_only");
            assert_eq!(result["stats"]["result_bytes"], 1002);
            assert!(answer.to_string().len() <= limit, "{answer}");
        }
    }

    #[test]
    fn transaction_result_bounds_introduced_diagnostics_delta_under_limit() {
        let introduced: Vec<Value> = (0..20)
            .map(|i| {
                json!({
                    "file": format!("src/p/File{i}.java"),
                    "range": {"start": {"line": i, "character": 0}, "end": {"line": i, "character": 5}},
                    "severity": "error",
                    "code": "J08001",
                    "message": "incompatible types: String cannot be converted to int",
                    "tags": [],
                    "relatedInformation": [],
                    "rule": null,
                    "fixes": []
                })
            })
            .collect();
        let evaluation = json!({
            "ok": false,
            "result": null,
            "tx": {
                "status": "rolled_back",
                "files_changed": 1,
                "diff": "",
                "diagnostics_delta": {"fixed": 1, "introduced": introduced},
                "error": "transaction introduces 20 error-level diagnostics"
            },
            "truncated": false,
            "stats": {"diff_bytes": 0}
        });
        let limit = 512;
        let outcome = EvalOutcome::success(vec![EvalItem::Result("null\n".into())])
            .with_evaluation(evaluation);
        let bounded = bounded(outcome, limit, true);
        let result = &bounded["structuredContent"];
        assert_eq!(bounded["isError"], true, "{bounded}");
        assert_eq!(result["tx"]["status"], "rolled_back", "{bounded}");
        assert_eq!(result["tx"]["diagnostics_delta"]["fixed"], 1, "{bounded}");
        assert_eq!(result["truncated"], true, "{bounded}");
        assert!(
            result["tx"]["diagnostics_delta"]["introduced"]
                .as_array()
                .unwrap()
                .len()
                < 20
        );
        assert!(bounded.to_string().len() <= limit, "{bounded}");
    }

    #[test]
    fn bound_evaluation_drops_oversized_result_before_trimming_introduced_errors() {
        let introduced = vec![
            json!({
                "file": "src/p/Use.java",
                "range": {"start": {"line": 3, "character": 12}, "end": {"line": 3, "character": 29}},
                "severity": "error",
                "code": "J08001",
                "message": "incompatible types: boolean cannot be converted to int",
                "tags": [],
                "relatedInformation": [],
                "rule": null,
                "fixes": []
            }),
            json!({
                "file": "src/p/Use.java",
                "range": {"start": {"line": 4, "character": 16}, "end": {"line": 4, "character": 34}},
                "severity": "error",
                "code": "J08001",
                "message": "incompatible types: int cannot be converted to boolean",
                "tags": [],
                "relatedInformation": [],
                "rule": null,
                "fixes": []
            }),
        ];
        let evaluation = json!({
            "ok": false,
            "result": "x".repeat(5_000),
            "tx": {
                "status": "rolled_back",
                "files_changed": 1,
                "diff": "",
                "diagnostics_delta": {"fixed": 0, "introduced": introduced},
                "error": "transaction introduces 2 error-level diagnostics"
            },
            "truncated": false,
            "stats": {"diff_bytes": 0}
        });
        let bounded = bound_evaluation(evaluation, 4096);
        assert!(bounded.to_string().len() <= 4096, "{bounded}");
        assert_eq!(bounded["truncated"], true, "{bounded}");
        assert!(bounded["result"].is_null(), "{bounded}");
        assert_eq!(bounded["tx"]["status"], "rolled_back", "{bounded}");
        assert_eq!(
            bounded["tx"]["diagnostics_delta"]["introduced"]
                .as_array()
                .unwrap()
                .len(),
            2,
            "{bounded}"
        );
    }
}
