// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Render diagnostic message templates as Markdown code spans.

use vlie_diagnostics::Diagnostic;

/// The message with each argument, the code it quotes, as a Markdown code
/// span, and the template's own text escaped (REQ-9877).
///
/// A template that wraps a placeholder in quotes, `'{0}'`, loses the quotes,
/// because the code span already marks the code. An argument that no code span
/// can hold, and a placeholder with no argument, leave the template as
/// [`Diagnostic::message`] renders it.
pub(super) fn markdown_message(diagnostic: &Diagnostic) -> String {
    let template = diagnostic.kind.message();
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            break;
        };
        let Ok(index) = after[..close].parse::<usize>() else {
            out.push_str(&escape_markdown(&rest[..=open]));
            rest = after;
            continue;
        };
        let mut before = &rest[..open];
        let mut tail = &after[close + 1..];
        let shown = match diagnostic.args.get(index) {
            Some(arg) => code_span(arg).unwrap_or_default(),
            None => escape_markdown(&rest[open..open + close + 2]),
        };
        if shown.starts_with('`')
            && let (Some(unquoted), Some(after)) =
                (before.strip_suffix('\''), tail.strip_prefix('\''))
        {
            (before, tail) = (unquoted, after);
        }
        out.push_str(&escape_markdown(before));
        out.push_str(&shown);
        rest = tail;
    }
    out.push_str(&escape_markdown(rest));
    out
}

/// `text` as a Markdown code span, with a fence longer than any backtick run
/// inside it, or `None` for text without a character to show.
///
/// A line break inside a span reads as a space, and a blank line would end the
/// paragraph that holds the span, so the lines are joined. A renderer takes one
/// space off each end of a span that has both, so such text gets one more.
fn code_span(text: &str) -> Option<String> {
    let text = if text.contains(['\n', '\r']) {
        let lines = text.split(['\n', '\r']).map(str::trim);
        let lines: Vec<&str> = lines.filter(|line| !line.is_empty()).collect();
        std::borrow::Cow::Owned(lines.join(" "))
    } else {
        std::borrow::Cow::Borrowed(text)
    };
    if text.is_empty() {
        return None;
    }
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest + 1);
    let stripped = text.starts_with(' ') && text.ends_with(' ') && !text.trim().is_empty();
    let pad = if text.starts_with('`') || text.ends_with('`') || stripped {
        " "
    } else {
        ""
    };
    Some(format!("{fence}{pad}{text}{pad}{fence}"))
}

/// `text` with every character that Markdown reads as markup escaped.
pub(super) fn escape_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '#') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}
