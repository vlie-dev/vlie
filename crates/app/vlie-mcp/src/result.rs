// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::io::{self, Write};

use serde_json::{Value, json};

use crate::protocol::{complete, server_metadata};
use crate::{EvalItem, EvalOutcome};

/// Attach advisory server identity when the configured result budget has
/// room after preserving the evaluation value, diagnostics and provenance.
pub fn bounded_response(
    mut outcome: EvalOutcome,
    limit: usize,
    modern: bool,
    version: &str,
) -> Value {
    let mut result = bounded_content(&mut outcome, limit, modern);
    if modern {
        let metadata = server_metadata(version);
        let additional = ",\"_meta\":".len() + encoded_size(&metadata, limit);
        if additional <= limit && encoded_size(&result, limit - additional) <= limit - additional {
            result["_meta"] = metadata;
        }
        add_structured_text(&mut result, limit, outcome.text_sources.as_deref());
    }
    result
}

/// Offer the final structured result as serialized JSON to text-only clients
/// when the complete copy fits. Keep the existing CLI value, diagnostic text
/// and final provenance block in their positions relative to one another.
fn add_structured_text(result: &mut Value, limit: usize, records: Option<&str>) {
    let Some(structured) = result.get("structuredContent") else {
        return;
    };
    let Some(content) = result["content"].as_array() else {
        return;
    };
    let remaining =
        limit.saturating_sub(encoded_size(result, limit) + usize::from(!content.is_empty()));
    let text_room = remaining.saturating_sub(EMPTY_TEXT_BLOCK_BYTES);
    // JSON inside a text block takes at least the bytes of its JSON encoding.
    // Do not construct an obviously oversized duplicate.
    if encoded_size(structured, text_room) > text_room {
        return;
    }
    let text = structured.to_string();
    if text_block_size(&text) > remaining
        || content
            .iter()
            .any(|block| block["text"].as_str() == Some(text.as_str()))
    {
        return;
    }
    let provenance_last = records.is_some_and(|records| {
        content
            .last()
            .is_some_and(|block| block["text"].as_str() == Some(records))
    });
    let index = content.len() - usize::from(provenance_last);
    result["content"]
        .as_array_mut()
        .expect("content is an array")
        .insert(index, text_block(text));
}

/// Render bounded result content before optional implementation identity and
/// structured text-copy metadata are added. Keeps the complete value and
/// mandatory provenance under the supplied output limit.
pub fn bounded_content(outcome: &mut EvalOutcome, limit: usize, modern: bool) -> Value {
    let Some(mut evaluation) = outcome.evaluation.take() else {
        return bounded_items(
            &outcome.items,
            outcome.text_sources.as_deref(),
            outcome.is_error,
            limit,
            modern,
        );
    };
    if !valid_evaluation(&evaluation) {
        return bounded_items(
            &[EvalItem::Text(
                "invalid evaluation metadata from the host".into(),
            )],
            outcome.text_sources.as_deref(),
            true,
            limit,
            modern,
        );
    }
    let result_text = match outcome.items.first() {
        Some(EvalItem::Result(text)) => Some(text.as_str()),
        _ => None,
    };
    let mut result = bounded_items(
        &outcome.items,
        outcome.text_sources.as_deref(),
        outcome.is_error,
        limit,
        modern,
    );
    if result["isError"] == true && !outcome.is_error {
        mark_evaluation_error(
            &mut evaluation,
            &result,
            outcome.text_sources.as_deref(),
            limit,
        );
        outcome.is_error = true;
    }
    // The full reserve excludes the diff; its bounded count need not walk
    // diagnostically dense payloads beyond the available envelope.
    let diff = std::mem::replace(&mut evaluation["tx"]["diff"], json!(""));
    let envelope_room = limit.saturating_sub(encoded_size(&shell(outcome.is_error, modern), limit));
    let reserve = encoded_size(&evaluation, envelope_room).min(envelope_room);
    evaluation["tx"]["diff"] = diff;
    let mut omitted_content = false;
    if reserve > limit.saturating_sub(encoded_size(&result, limit)) {
        let minimal = minimum_evaluation_size(&evaluation, true);
        let item_limit = limit.saturating_sub(reserve.max(minimal));
        if item_limit >= crate::MIN_OUTPUT_BYTES {
            // The structured value is kept whole. Its duplicate text can
            // yield space to diagnostics, provenance and the diff.
            omitted_content = result_text.is_some() && !outcome.is_error;
            result = bounded_items(
                &outcome.items[usize::from(omitted_content)..],
                outcome.text_sources.as_deref(),
                outcome.is_error,
                item_limit,
                modern,
            );
        } else {
            omitted_content = !outcome.items.is_empty();
            result = shell(outcome.is_error, modern);
            if let Some(records) = &outcome.text_sources {
                if text_block_size(records) + 1 + encoded_size(&result, limit) + minimal <= limit {
                    result["content"] = json!([text_block(records.clone())]);
                } else {
                    result["isError"] = json!(true);
                }
            }
        }
    }
    if result["isError"] == true && evaluation["ok"] == true {
        mark_evaluation_error(
            &mut evaluation,
            &result,
            outcome.text_sources.as_deref(),
            limit,
        );
    }
    let room = limit.saturating_sub(encoded_size(&result, limit));
    let mut evaluation = trim_evaluation(evaluation, room);
    if omitted_content || result["truncated"] == true {
        evaluation["truncated"] = json!(true);
    }
    if evaluation["ok"] == false {
        result["isError"] = json!(true);
    }
    install_evaluation(&mut result, evaluation, result_text, limit);
    fit_transaction_metadata(result, limit, modern)
}

/// Merge the bounded evaluation metadata and include the CLI text when it fits.
fn install_evaluation(
    result: &mut Value,
    evaluation: Value,
    result_text: Option<&str>,
    limit: usize,
) {
    // Compute the optional text representation before moving the evaluation
    // fields into the result. Check its encoded size before creating a block.
    let evaluation_text = (evaluation["tx"]["status"] != "read_only" && result_text.is_some())
        .then(|| format!("{evaluation}\n"));
    if let Value::Object(fields) = evaluation
        && let Some(content) = result["structuredContent"].as_object_mut()
    {
        content.extend(fields);
    }
    if let (Some(text), Some(first_result)) = (evaluation_text, result_text) {
        let size = encoded_size(result, limit);
        if size <= limit
            && let Some(content) = result["content"].as_array_mut()
        {
            let replaced = content
                .first()
                .filter(|first| first["text"].as_str() == Some(first_result))
                .map(|block| encoded_size(block, limit));
            let available = (limit - size) + replaced.unwrap_or(0);
            let comma = usize::from(replaced.is_none() && !content.is_empty());
            if text_block_size(&text) + comma <= available {
                let block = text_block(text);
                if replaced.is_some() {
                    content[0] = block;
                } else {
                    content.insert(0, block);
                }
            }
        }
    }
}

/// Keep the outer tool error and the shared evaluation report in agreement,
/// whether the original item pass or the smaller second pass refused output.
fn mark_evaluation_error(
    evaluation: &mut Value,
    result: &Value,
    sources: Option<&str>,
    limit: usize,
) {
    evaluation["ok"] = json!(false);
    evaluation["stats"]["result_bytes"] = json!(encoded_size(&evaluation["result"], usize::MAX));
    evaluation["stats"]["max_output_bytes"] = json!(limit);
    evaluation["result"] = Value::Null;
    let message = result["content"][0]["text"]
        .as_str()
        .filter(|text| Some(*text) != sources)
        .unwrap_or("required output exceeds max_output_bytes");
    evaluation["tx"]["error"] = json!(message);
    evaluation["truncated"] = json!(true);
}

fn valid_evaluation(value: &Value) -> bool {
    let tx = &value["tx"];
    let stats = &value["stats"];
    value["ok"].is_boolean()
        && value.get("result").is_some()
        && value["truncated"].is_boolean()
        && matches!(
            tx["status"].as_str(),
            Some(
                "read_only"
                    | "dry_run"
                    | "committed"
                    | "conflict"
                    | "rolled_back"
                    | "refused"
                    | "restore_incomplete"
            )
        )
        && tx["files_changed"].is_u64()
        && tx["diff"].is_string()
        && stats["diff_bytes"].is_u64()
        && stats.get("result_bytes").is_none_or(Value::is_u64)
        && tx
            .get("diagnostics_delta")
            .is_none_or(|delta| delta["fixed"].is_u64() && delta["introduced"].is_array())
}

fn minimum_evaluation_size(evaluation: &Value, omit_result: bool) -> usize {
    let tx = &evaluation["tx"];
    let stats = &evaluation["stats"];
    let contains_value = !evaluation["result"].is_null();
    let mut minimum = json!({
        "ok": evaluation["ok"] == true && !(omit_result && contains_value),
        "result": null,
        "tx": {
            "status": tx["status"],
            "files_changed": tx["files_changed"],
            "diff": ""
        },
        "truncated": true,
        "stats": {"diff_bytes": stats["diff_bytes"]}
    });
    if let Some(delta) = tx.get("diagnostics_delta") {
        minimum["tx"]["diagnostics_delta"] = json!({"fixed":delta["fixed"],"introduced":[]});
    }
    if omit_result && contains_value {
        minimum["stats"]["result_bytes"] = json!(encoded_size(&evaluation["result"], usize::MAX));
    } else if let Some(size) = stats.get("result_bytes") {
        minimum["stats"]["result_bytes"] = size.clone();
    }
    let bytes = encoded_size(&minimum, usize::MAX);
    #[cfg(feature = "test-utils")]
    MINIMUM_COPY_BYTES.with(|copied| copied.set(bytes));
    if omit_result {
        bytes
    } else {
        bytes - "null".len() + encoded_size(&evaluation["result"], usize::MAX)
    }
}

/// At the smallest tool output bounds, even a transaction with an empty diff
/// and no diagnostic entries may be too large beside the MCP envelope.
fn fit_transaction_metadata(mut result: Value, limit: usize, modern: bool) -> Value {
    if encoded_size(&result, limit) <= limit {
        return result;
    }
    // Empty arrays and the optional result-size statistic carry no
    // transaction outcome. Never drop one half of a diagnostic pair.
    result["structuredContent"]["truncated"] = json!(true);
    if result["structuredContent"]["diagnostics"]
        .as_array()
        .is_some_and(Vec::is_empty)
        && let Some(fields) = result["structuredContent"].as_object_mut()
    {
        fields.remove("diagnostics");
    }
    if encoded_size(&result, limit) > limit
        && let Some(stats) = result["structuredContent"]["stats"].as_object_mut()
    {
        stats.remove("result_bytes");
    }
    if encoded_size(&result, limit) > limit
        && let Some(delta) = result
            .pointer_mut("/structuredContent/tx/diagnostics_delta")
            .and_then(Value::as_object_mut)
        && delta
            .get("introduced")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty)
    {
        delta.remove("introduced");
    }
    if encoded_size(&result, limit) <= limit {
        return result;
    }

    // An unusually large metadata record can itself exhaust the budget.
    // Report the size error while retaining the outcome of any attempted
    // write. A caller must be able to distinguish a committed edit from
    // one that was refused, even if its detailed report cannot be sent.
    let report = &result["structuredContent"];
    let mut compact = complete(
        json!({
            "content": [],
            "isError": true,
            "structuredContent": {
                "ok": false,
                "truncated": true,
                "tx": {
                    "status": report["tx"]["status"],
                    "files_changed": report["tx"]["files_changed"],
                    "error": "max_output_bytes"
                },
                "stats": {"diff_bytes": report["stats"]["diff_bytes"]}
            }
        }),
        modern,
    );
    let fixed = &report["tx"]["diagnostics_delta"]["fixed"];
    if !fixed.is_null() {
        compact["structuredContent"]["tx"]["diagnostics_delta"] = json!({"fixed": fixed});
        if encoded_size(&compact, limit) > limit
            && let Some(tx) = compact["structuredContent"]["tx"].as_object_mut()
        {
            tx.remove("diagnostics_delta");
        }
    }
    if encoded_size(&compact, limit) <= limit {
        return compact;
    }
    // An embedding host can also supply malformed evaluation metadata.
    bounded_items(
        &[EvalItem::Text(
            "transaction metadata exceeds max_output_bytes".into(),
        )],
        None,
        true,
        limit,
        modern,
    )
}

/// Bound the shared CLI evaluation object by its encoded byte length. The
/// CLI passes at least `MIN_OUTPUT_BYTES - 1` to leave space for its newline.
pub fn bound_evaluation(value: Value, limit: usize) -> Value {
    let value = if valid_evaluation(&value) {
        value
    } else {
        json!({
            "ok": false,
            "result": null,
            "tx": {
                "status": "refused",
                "files_changed": 0,
                "diff": "",
                "error": "invalid evaluation metadata from the host"
            },
            "truncated": false,
            "stats": {"diff_bytes": 0}
        })
    };
    let mut value = trim_evaluation(value, limit);
    if encoded_size(&value, limit) > limit
        && let Some(stats) = value["stats"].as_object_mut()
    {
        stats.remove("result_bytes");
    }
    if encoded_size(&value, limit) > limit
        && let Some(delta) = value
            .pointer_mut("/tx/diagnostics_delta")
            .and_then(Value::as_object_mut)
        && delta
            .get("introduced")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty)
    {
        delta.remove("introduced");
    }
    if encoded_size(&value, limit) > limit {
        // Extra embedding-host metadata must not exhaust the CLI budget.
        // The known status and counts fit at the supported minimum.
        let mut compact = json!({
            "ok":false,
            "result":null,
            "tx":{
                "status":value["tx"]["status"],
                "files_changed":value["tx"]["files_changed"],
                "diff":""
            },
            "truncated":true,
            "stats":{"diff_bytes":value["stats"]["diff_bytes"]}
        });
        if let Some(fixed) = value["tx"]["diagnostics_delta"].get("fixed") {
            compact["tx"]["diagnostics_delta"] = json!({"fixed":fixed});
        }
        value = compact;
    }
    value
}

/// Trim the variable-sized fields. The MCP wrapper handles mandatory
/// metadata that cannot fit even after trimming.
fn trim_evaluation(mut value: Value, limit: usize) -> Value {
    if evaluation_size(&value) <= limit {
        return value;
    }
    value["truncated"] = json!(true);
    let diff = match std::mem::replace(&mut value["tx"]["diff"], json!("")) {
        Value::String(diff) => diff,
        _ => String::new(),
    };
    if evaluation_size(&value) > limit
        && !value["result"].is_null()
        && minimum_evaluation_size(&value, false) > limit
    {
        let size = encoded_size(&value["result"], usize::MAX);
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
    let mut size = evaluation_size(&value);
    if size > limit
        && let Some(introduced) = value
            .get_mut("tx")
            .and_then(|tx| tx.get_mut("diagnostics_delta"))
            .and_then(|delta| delta.get_mut("introduced"))
            .and_then(Value::as_array_mut)
    {
        // Every removed element eliminates exactly its encoded bytes and,
        // unless it was the only one, its preceding comma.
        while size > limit
            && let Some(diagnostic) = introduced.pop()
        {
            size -= encoded_size(&diagnostic, usize::MAX) + usize::from(!introduced.is_empty());
        }
    }
    if evaluation_size(&value) > limit
        && let Some(tx) = value["tx"].as_object_mut()
    {
        tx.remove("error");
    }
    if evaluation_size(&value) > limit
        && let Some(stats) = value["stats"].as_object_mut()
    {
        stats.remove("max_output_bytes");
    }
    let budget = limit.saturating_sub(evaluation_size(&value));
    let end = encoded_prefix(&diff, budget);
    value["tx"]["diff"] = json!(&diff[..end]);
    value
}

#[cfg(feature = "test-utils")]
thread_local! {
    static EVALUATION_SIZE_CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static MINIMUM_COPY_BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn evaluation_size(value: &Value) -> usize {
    #[cfg(feature = "test-utils")]
    EVALUATION_SIZE_CHECKS.with(|checks| checks.set(checks.get() + 1));
    encoded_size(value, usize::MAX)
}

fn bounded_items(
    items: &[EvalItem],
    sources: Option<&str>,
    is_error: bool,
    limit: usize,
    modern: bool,
) -> Value {
    let mut result = shell(is_error, modern);
    let base = encoded_size(&result, usize::MAX);
    // Hold back the whole provenance block. Account for an omission summary
    // only when there really are omissions.
    let mut size = base;
    if let Some(records) = sources {
        let bytes = text_block_size(records);
        if size + bytes > limit {
            return bounded_items(
                &[EvalItem::Text(format!(
                    "the text sources of the unsaved files take {bytes} bytes, more than max_output_bytes leaves"
                ))],
                None,
                true,
                limit,
                modern,
            );
        }
        size += bytes;
    }

    // Size the prefix without cloning payloads. Materialize only the final
    // retained prefix, after accounting for the omission summary.
    let mut kept = Vec::new();
    let mut diagnostics_count = 0;
    let mut omissions = Omissions::default();
    let mut first_omitted_text = None;
    for item in items {
        let (text, diagnostic) = item_parts(item);
        if omissions.count == 0 {
            let block_size =
                text_block_size(text) + usize::from(!kept.is_empty() || sources.is_some());
            let diagnostic_size = diagnostic.map_or(0, |object| {
                encoded_size(object, limit) + usize::from(diagnostics_count != 0)
            });
            let item_size = block_size + diagnostic_size;
            if size + item_size <= limit {
                size += item_size;
                kept.push(item_size);
                diagnostics_count += usize::from(diagnostic.is_some());
                continue;
            }
            if matches!(item, EvalItem::Text(_)) {
                first_omitted_text = Some(text);
            }
        }
        if matches!(item, EvalItem::Result(_)) {
            return value_error(text, sources, limit, modern);
        }
        omissions.record(diagnostic);
    }

    let mut partial = None;
    if omissions.count > 0 {
        loop {
            let mut summary =
                json!({"omittedResults":omissions.count,"omittedFiles":omissions.files.len()});
            if size + summary_size(&summary) <= limit {
                if let Some(text) = first_omitted_text {
                    summary["partialResults"] = json!(1);
                    let budget = limit.saturating_sub(
                        size + summary_size(&summary)
                            + usize::from(!kept.is_empty() || sources.is_some()),
                    );
                    partial = clip_text(text, budget);
                    if partial.is_none()
                        && let Some(summary) = summary.as_object_mut()
                    {
                        summary.remove("partialResults");
                    }
                }
                result["truncated"] = json!(true);
                result["summary"] = summary;
                break;
            }
            let Some(item_size) = kept.pop() else {
                // A provenance block may leave no room for even the omission
                // summary. Mark the tool error and keep that block whole.
                result["isError"] = json!(true);
                if size + ",\"truncated\":true".len() <= limit {
                    result["truncated"] = json!(true);
                }
                break;
            };
            let item = &items[kept.len()];
            let (text, diagnostic) = item_parts(item);
            if matches!(item, EvalItem::Result(_)) {
                return value_error(text, sources, limit, modern);
            }
            first_omitted_text = matches!(item, EvalItem::Text(_)).then_some(text);
            omissions.record(diagnostic);
            size -= item_size;
        }
    }

    materialize_items(&mut result, &items[..kept.len()], sources, partial);
    result
}

/// Materialize precisely the retained item prefix, followed by any clipped
/// item and the whole provenance record.
fn materialize_items(
    result: &mut Value,
    items: &[EvalItem],
    sources: Option<&str>,
    partial: Option<Value>,
) {
    let mut content = Vec::new();
    let mut diagnostics = Vec::new();
    for item in items {
        let (text, diagnostic) = item_parts(item);
        content.push(text_block(text.to_owned()));
        diagnostics.extend(diagnostic.cloned());
    }
    content.extend(partial);
    if let Some(records) = sources {
        content.push(text_block(records.to_owned()));
    }
    result["content"] = Value::Array(content);
    result["structuredContent"]["diagnostics"] = Value::Array(diagnostics);
}

fn item_parts(item: &EvalItem) -> (&str, Option<&Value>) {
    match item {
        EvalItem::Result(text) | EvalItem::Text(text) => (text, None),
        EvalItem::Diagnostic { object, text } => (text, Some(object)),
    }
}

fn value_error(text: &str, sources: Option<&str>, limit: usize, modern: bool) -> Value {
    bounded_items(
        &[EvalItem::Text(format!(
            "max_output_bytes ({limit}) cannot hold the {}-byte result",
            text_block_size(text)
        ))],
        sources,
        true,
        limit,
        modern,
    )
}

fn shell(is_error: bool, modern: bool) -> Value {
    complete(
        json!({"content":[],"structuredContent":{"diagnostics":[]},"isError":is_error}),
        modern,
    )
}

const EMPTY_TEXT_BLOCK_BYTES: usize = r#"{"type":"text","text":""}"#.len();

/// Exact encoded byte length of a text content block, without allocation.
pub fn text_block_size(text: &str) -> usize {
    EMPTY_TEXT_BLOCK_BYTES + text.chars().map(encoded_char_width).sum::<usize>()
}

#[cfg(feature = "test-utils")]
thread_local! {
    static TEXT_BLOCKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Create a protocol text content block, taking ownership of its text.
pub fn text_block(text: String) -> Value {
    #[cfg(feature = "test-utils")]
    TEXT_BLOCKS.with(|blocks| blocks.set(blocks.get() + 1));
    let mut block = json!({"type":"text"});
    block["text"] = Value::String(text);
    block
}

fn summary_size(summary: &Value) -> usize {
    // Includes both field names and the commas that precede them.
    ",\"truncated\":true,\"summary\":".len() + summary.to_string().len()
}

fn clip_text(text: &str, budget: usize) -> Option<Value> {
    let remaining = budget.checked_sub(EMPTY_TEXT_BLOCK_BYTES)?;
    let end = encoded_prefix(text, remaining);
    (end > 0 && end < text.len()).then(|| text_block(text[..end].to_owned()))
}

/// The byte offset of the longest prefix fitting the JSON string budget.
fn encoded_prefix(text: &str, mut remaining: usize) -> usize {
    let mut end = 0;
    for ch in text.chars() {
        let width = encoded_char_width(ch);
        let Some(left) = remaining.checked_sub(width) else {
            break;
        };
        remaining = left;
        end += ch.len_utf8();
    }
    end
}

fn encoded_char_width(ch: char) -> usize {
    // serde_json writes these short escapes and uses \u00XX for the other
    // C0 controls. Other characters keep their UTF-8 bytes.
    match ch {
        '"' | '\\' | '\u{8}' | '\t' | '\n' | '\u{c}' | '\r' => 2,
        '\0'..='\u{1f}' => 6,
        _ => ch.len_utf8(),
    }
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
        limit.saturating_add(1)
    } else {
        limit - counter.0
    }
}



/// Counts collected by the result encoder's test instrumentation.
#[cfg(feature = "test-utils")]
#[derive(Debug, Default)]
pub struct ResultCounters {
    /// Text blocks materialized by the encoder.
    pub text_blocks: usize,
    /// Bytes in the last minimum transaction envelope estimate.
    pub minimum_copy_bytes: usize,
    /// Whole-evaluation encodings performed by the size preflight.
    pub evaluation_size_checks: usize,
}

/// Reset the calling thread's result encoding instrumentation.
#[cfg(feature = "test-utils")]
pub fn reset_result_counters() {
    TEXT_BLOCKS.with(|blocks| blocks.set(0));
    MINIMUM_COPY_BYTES.with(|bytes| bytes.set(0));
    EVALUATION_SIZE_CHECKS.with(|checks| checks.set(0));
}

/// Read the calling thread's result encoding instrumentation.
#[cfg(feature = "test-utils")]
pub fn result_counters() -> ResultCounters {
    ResultCounters {
        text_blocks: TEXT_BLOCKS.with(std::cell::Cell::get),
        minimum_copy_bytes: MINIMUM_COPY_BYTES.with(std::cell::Cell::get),
        evaluation_size_checks: EVALUATION_SIZE_CHECKS.with(std::cell::Cell::get),
    }
}
