// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::io::{self, Write};

use serde_json::{Value, json};

use crate::protocol::complete;
use crate::{EvalItem, EvalOutcome};

pub(crate) fn bounded(outcome: EvalOutcome, limit: usize, modern: bool) -> Value {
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
    let mut remaining = budget.checked_sub(text_block(String::new()).to_string().len())?;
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
    (end > 0 && end < text.len()).then(|| text_block(text[..end].to_owned()))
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
