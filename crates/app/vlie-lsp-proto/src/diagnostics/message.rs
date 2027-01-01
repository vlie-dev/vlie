// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Render diagnostic message templates as Markdown code spans.

use vlie_diagnostics::Diagnostic;

/// The message with each argument, the code it quotes, as a Markdown code
/// span, and the template's own text escaped (REQ-9877).
///
/// A template that wraps a placeholder in quotes, `'{0}'`, loses the quotes,
/// because the code span already marks the code.
pub fn markdown_message(diagnostic: &Diagnostic) -> String {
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
        if before.ends_with('\'') && tail.starts_with('\'') {
            before = &before[..before.len() - 1];
            tail = &tail[1..];
        }
        out.push_str(&escape_markdown(before));
        match diagnostic.args.get(index) {
            Some(arg) => out.push_str(&code_span(arg)),
            None => out.push_str(&escape_markdown(&rest[open..open + close + 2])),
        }
        rest = tail;
    }
    out.push_str(&escape_markdown(rest));
    out
}

/// `text` as a Markdown code span, with a fence longer than any backtick run
/// inside it.
fn code_span(text: &str) -> String {
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest + 1);
    let pad = if text.starts_with('`') || text.ends_with('`') {
        " "
    } else {
        ""
    };
    format!("{fence}{pad}{text}{pad}{fence}")
}

fn escape_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '#') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_diagnostics::DiagnosticKind;

    #[test]
    fn a_code_span_survives_backticks_inside() {
        assert_eq!(code_span("List<T>"), "`List<T>`");
        assert_eq!(code_span("a`b"), "``a`b``");
        assert_eq!(code_span("`x"), "`` `x ``");
    }

    /// REQ-9877: the quoted code becomes a code span, its quotes go, and
    /// the template's text is escaped.
    #[test]
    fn a_markdown_message_quotes_its_arguments_as_code() {
        let kind = DiagnosticKind::ALL
            .iter()
            .copied()
            .find(|k| k.message().contains("'{0}'"))
            .expect("some message quotes its first argument");
        let diagnostic = Diagnostic::with_args(
            kind,
            rowan::TextRange::new(0.into(), 1.into()),
            [smol_str::SmolStr::from("Map<K, V>")],
        );
        let rendered = markdown_message(&diagnostic);
        assert!(rendered.contains("`Map<K, V>`"), "{rendered}");
        assert!(!rendered.contains("'`"), "{rendered}");
    }
}
