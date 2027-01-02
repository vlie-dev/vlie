// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Group J: document, range and on-type formatting, judged by a second
//! pass: formatting the formatted text must return no edits (ADR-0488).

use std::path::PathBuf;
use vlie_bench_harness::java_source::skipped;

use serde_json::{Value, json};

use crate::servers::Plan;
use crate::servers::catalog::Spec;
use crate::servers::session::{Session, provider_options};
use vlie_bench_harness::facts::check;
use vlie_bench_harness::facts::positions::{Category, Site};
use vlie_bench_harness::facts::schema::Pos;
use vlie_bench_harness::judge::{self, failed};
use vlie_bench_harness::lsp_client::Message;
use vlie_bench_harness::outcome::Outcome;

use super::{Doc, file_text, not_offered, offered, to_last_byte};
use vlie_bench_harness::lsp_client::answers::{apply_edits, lsp_position, lsp_range, offset};

/// The formatting options every request sends.
fn options() -> Value {
    json!({"tabSize": 4, "insertSpaces": true})
}

pub(super) fn run(session: &mut Session<'_>, plan: &Plan) {
    document_formatting(session, plan);
    range_formatting(session, plan);
    on_type_formatting(session, plan);
    formatted_file(session, plan);
}

/// The edits of a formatting answer, none for `null`.
fn edits(answer: &Value) -> Vec<Value> {
    answer.as_array().cloned().unwrap_or_default()
}

/// Send `method` for `doc` and return the response, recording the send for
/// the cached rule (REQ-3952); `None` when it repeats one with no edit since.
fn send(
    session: &mut Session<'_>,
    doc: &Doc,
    method: &str,
    params: Value,
) -> Option<anyhow::Result<vlie_bench_harness::lsp_client::Response>> {
    let repeated = session.repeats(method, &doc.uri);
    let response = session.request(method, params);
    (!repeated).then_some(response)
}

/// `text` with a formatting `answer`'s edits applied, or `None` when they
/// don't apply or change nothing.
pub fn reformatted(text: &str, answer: &Value) -> Option<String> {
    apply_edits(text, &edits(answer)).filter(|formatted| formatted != text)
}

/// Where line `last` is once a text of `before` lines has `after` lines, the
/// lines added or removed above it.
pub fn moved_line(last: u32, before: usize, after: usize) -> Option<u32> {
    let moved = i64::try_from(after).ok()? - i64::try_from(before).ok()?;
    u32::try_from(i64::from(last).checked_add(moved)?).ok()
}

/// Apply `answer`'s edits to `doc` through `didChange` and send `method`
/// again with `params`, passing when the first answer changed the text and
/// the second has no edits.
fn second_pass_is_empty(
    session: &mut Session<'_>,
    doc: &mut Doc,
    answer: &Value,
    method: &str,
    params: Value,
) -> bool {
    let Some(formatted) = reformatted(&doc.text, answer) else {
        return false;
    };
    if doc.replace(session, formatted).is_err() {
        return false;
    }
    match send(session, doc, method, params) {
        Some(Ok(response)) => response.result.is_ok_and(|a| check::is_empty(&a)),
        _ => false,
    }
}

/// J1: document formatting on the largest file and on the file nearest
/// 1,000 lines.
fn document_formatting(session: &mut Session<'_>, plan: &Plan) {
    let Some(spec) = offered(session, "J1") else {
        return;
    };
    let mut files = Vec::new();
    if let Some(site) = session.facts.largest_file(u32::MAX) {
        files.push(("largest file", site.file));
    }
    let lengths = session
        .facts
        .positions(Category::SourceFile, usize::MAX)
        .into_iter()
        .filter_map(|s| Some((file_text(&s)?.lines().count(), s.file)));
    if let Some(file) = nearest_lines(lengths, 1000) {
        files.push(("1,000-line file", file));
    }
    for round in 0..plan.rounds {
        for (kind, file) in &files {
            let outcome = format_twice(session, spec, file);
            session.record(spec, &format!("{}, {kind}", spec.title), round, outcome);
        }
    }
}

/// Of `files`, each with its line count, the one nearest `lines`, the first
/// in path order among equals.
pub fn nearest_lines(
    files: impl IntoIterator<Item = (usize, PathBuf)>,
    lines: usize,
) -> Option<PathBuf> {
    files
        .into_iter()
        .map(|(count, file)| (count.abs_diff(lines), file))
        .min()
        .map(|(_, file)| file)
}

/// Format `file` with a statement's indentation planted wrong, so there is
/// something to format whatever its style, timing the first answer. Passes
/// when that answer changes the text and formatting its result again returns
/// no edits; the original text is put back.
pub fn format_twice(
    session: &mut Session<'_>,
    spec: &Spec,
    file: &std::path::Path,
) -> (Outcome, Option<f64>) {
    let mut doc = match Doc::open(session, file) {
        Ok(doc) => doc,
        Err(e) => return failed(&e),
    };
    let Some(planted) = plant(&doc.text, 0, ";") else {
        return (Outcome::NoSite, None);
    };
    if let Err(e) = doc.replace(session, planted.text) {
        return failed(&e);
    }
    let method = "textDocument/formatting";
    let params = json!({"textDocument": {"uri": doc.uri}, "options": options()});
    let outcome = match send(session, &doc, method, params.clone()) {
        None => (Outcome::Cached, None),
        Some(response) => judge::judge(response, to_last_byte(spec), |a| {
            second_pass_is_empty(session, &mut doc, a, method, params)
        }),
    };
    doc.restore(session);
    outcome
}

/// J2: range formatting of one method, from its declaration's line to its
/// closing brace's, with one of its statements' indentation planted wrong,
/// passing when the answer changes the text and the formatted range formats
/// to no edits.
fn range_formatting(session: &mut Session<'_>, plan: &Plan) {
    let Some(spec) = offered(session, "J2") else {
        return;
    };
    let methods: Vec<(Site, (u32, u32))> = session
        .facts
        .positions(Category::MethodWithCallers, usize::MAX)
        .into_iter()
        .filter_map(|s| {
            let text = file_text(&s)?;
            let (first, last) = method_lines(&text, s.position)?;
            let lines: Vec<&str> = text.split('\n').collect();
            let planted = planting_line(&lines, first, ";")?;
            (planted < last as usize).then_some((s, (first, last)))
        })
        .collect();
    let methods = super::evenly(&methods, plan.positions);
    for round in 0..plan.rounds {
        for (site, lines) in &methods {
            let outcome = format_range(session, spec, site, *lines);
            session.record(spec, spec.title, round, outcome);
        }
    }
}

fn format_range(
    session: &mut Session<'_>,
    spec: &Spec,
    site: &Site,
    (first, last): (u32, u32),
) -> (Outcome, Option<f64>) {
    let mut doc = match Doc::open(session, &site.file) {
        Ok(doc) => doc,
        Err(e) => return failed(&e),
    };
    let Some(planted) = plant(&doc.text, first, ";") else {
        return (Outcome::NoSite, None);
    };
    if let Err(e) = doc.replace(session, planted.text) {
        return failed(&e);
    }
    let method = "textDocument/rangeFormatting";
    let before = json!({"textDocument": {"uri": doc.uri}, "options": options(),
        "range": lsp_range(Pos(first, 0), Pos(last + 1, 0))});
    let response = session.request(method, before);
    let lines = doc.text.lines().count();
    let outcome = judge::judge(response, to_last_byte(spec), |a| {
        let Some(formatted) = reformatted(&doc.text, a) else {
            return false;
        };
        // The method's last line moves by the lines the edits added.
        let Some(last) = moved_line(last, lines, formatted.lines().count()) else {
            return false;
        };
        let after = json!({"textDocument": {"uri": doc.uri}, "options": options(),
            "range": lsp_range(Pos(first, 0), Pos(last + 1, 0))});
        if doc.replace(session, formatted).is_err() {
            return false;
        }
        session
            .request(method, after)
            .is_ok_and(|r| r.result.is_ok_and(|a| check::is_empty(&a)))
    });
    doc.restore(session);
    outcome
}

/// The lines of the method whose name starts at `at`: its own line to the
/// line of the brace closing its body, matched by counting braces.
pub fn method_lines(text: &str, at: Pos) -> Option<(u32, u32)> {
    let bytes = text.as_bytes();
    let mut i = offset(text, at)?;
    // The braces of the body, and the parentheses of the parameters before
    // it, whose annotations hold braces and semicolons of their own.
    let (mut braces, mut parentheses) = (0u32, 0u32);
    while i < bytes.len() {
        if let Some(end) = skipped(text, i) {
            i = end;
            continue;
        }
        match bytes[i] {
            b'(' => parentheses += 1,
            b')' => parentheses = parentheses.saturating_sub(1),
            b';' if braces == 0 && parentheses == 0 => return None,
            b'{' if parentheses == 0 => braces += 1,
            b'}' if parentheses == 0 => {
                braces = braces.checked_sub(1)?;
                if braces == 0 {
                    let line = text[..i].matches('\n').count() as u32;
                    return Some((at.line(), line));
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// The spaces J3 adds before a statement to plant its deviation.
const PLANTED_INDENT: &str = "       ";

/// J3: on-type formatting after `;`, `}` and a newline, at the first such
/// place after a local's use, each where the server lists the character as
/// a trigger. A deviation is planted through `didChange` first: seven spaces
/// added before the statement whose `;` was typed, the indentation taken from
/// a nested `}`, or an empty line typed after a statement. Passes when the
/// edits, applied, give that line its original indentation back, or the new
/// line the statement's, since a newline changes no other line (REQ-4006,
/// REQ-9972); the text is put back after.
fn on_type_formatting(session: &mut Session<'_>, plan: &Plan) {
    let Some(spec) = offered(session, "J3") else {
        return;
    };
    let triggers = on_type_triggers(&session.capabilities, session.client.notifications());
    let sites = session
        .facts
        .positions(Category::LocalIdentifier, plan.positions);
    for (ch, name) in [(";", "`;`"), ("}", "`}`"), ("\n", "a newline")] {
        let figure = format!("{} after {name}", spec.title);
        if !triggers.iter().any(|t| t == ch) {
            not_offered(session, spec, &figure);
            continue;
        }
        for round in 0..plan.rounds {
            for site in &sites {
                let outcome = on_type_at(session, site, ch);
                session.record(spec, &figure, round, outcome);
            }
        }
    }
}

/// The characters the server formats on as the user types, its first
/// trigger and the rest, from the `initialize` answer or a registration
/// among `messages` (REQ-3990).
pub fn on_type_triggers(capabilities: &Value, messages: &[Message]) -> Vec<String> {
    let options = provider_options(capabilities, messages, "documentOnTypeFormattingProvider");
    let mut triggers: Vec<String> = options["moreTriggerCharacter"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect();
    if let Some(first) = options["firstTriggerCharacter"].as_str() {
        triggers.push(first.to_string());
    }
    triggers
}

/// One on-type request at the first place after `site` where `ch` can be
/// planted, `no site` when the file has no such place after it.
fn on_type_at(session: &mut Session<'_>, site: &Site, ch: &str) -> (Outcome, Option<f64>) {
    let mut doc = match Doc::open(session, &site.file) {
        Ok(doc) => doc,
        Err(e) => return failed(&e),
    };
    let Some(planted) = plant(&doc.text, site.position.line(), ch) else {
        return (Outcome::NoSite, None);
    };
    if let Err(e) = doc.replace(session, planted.text.clone()) {
        return failed(&e);
    }
    let params = json!({"textDocument": {"uri": doc.uri}, "position": lsp_position(planted.at),
        "ch": ch, "options": options()});
    let response = session.request("textDocument/onTypeFormatting", params);
    let outcome = judge::judge(response, false, |a| planted.fixed_by(&edits(a)));
    doc.restore(session);
    outcome
}

/// A deviation planted before an on-type request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Planted {
    /// The text with the deviation planted and the character typed.
    pub text: String,
    /// The position just after the typed character.
    pub at: Pos,
    /// The line whose indentation the deviation changed.
    pub line: u32,
    /// That line's text without its indentation.
    pub content: String,
    /// The width of the line's original indentation, a tab counting four.
    pub width: usize,
}

impl Planted {
    /// Whether `edits`, applied to the planted text, leave the planted line
    /// with its content and its original indentation's width.
    pub fn fixed_by(&self, edits: &[Value]) -> bool {
        let Some(formatted) = apply_edits(&self.text, edits) else {
            return false;
        };
        formatted.lines().nth(self.line as usize).is_some_and(|l| {
            let content = l.trim_start();
            content.trim_end() == self.content
                && indent_width(&l[..l.len() - content.len()]) == self.width
        })
    }
}

/// The width of an indentation, a tab counting four columns as the options
/// state.
fn indent_width(indent: &str) -> usize {
    indent.chars().map(|c| if c == '\t' { 4 } else { 1 }).sum()
}

/// The first of `lines` at or after `from` where typing `ch` can be planted:
/// for `;` and a newline, a line ending in `;` whose statement starts on it,
/// the line above ending in `;`, `{` or `}`; for `}`, an indented line
/// holding only `}`.
fn planting_line(lines: &[&str], from: u32, ch: &str) -> Option<usize> {
    let fits = |(n, l): &(usize, &&str)| {
        let trimmed = l.trim();
        if ch == "}" {
            return trimmed == "}" && l.starts_with([' ', '\t']);
        }
        let above = lines[..*n].iter().rev().find(|a| !a.trim().is_empty());
        trimmed.ends_with(';')
            && !trimmed.starts_with(['/', '*'])
            && above.is_some_and(|a| a.trim_end().ends_with([';', '{', '}']))
    };
    let mut from_line = lines.iter().enumerate().skip(from as usize);
    from_line.find(fits).map(|(n, _)| n)
}

/// The deviation for typing `ch` at the first `planting_line` at or after
/// `from`: for `;`, that line given seven more spaces of indentation; for a
/// newline, an empty line typed after it, which must take the statement's
/// indentation; for `}`, the line moved to column 0.
pub fn plant(text: &str, from: u32, ch: &str) -> Option<Planted> {
    let lines: Vec<&str> = text.split('\n').collect();
    let n = planting_line(&lines, from, ch)?;
    let line = lines[n];
    let row = n as u32;
    let statement = line.trim_end();
    // What follows the statement on its line: trailing blanks, or the `\r`
    // of a CRLF line.
    let tail = &line[statement.len()..];
    let end = PLANTED_INDENT.len() as u32 + utf16_len(statement);
    let mut edited: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
    let at = match ch {
        "}" => {
            edited[n] = format!("}}{tail}");
            Pos(row, 1)
        }
        "\n" => {
            // The new line ends as the statement's does.
            let ending = if line.ends_with('\r') { "\r" } else { "" };
            edited.insert(n + 1, ending.to_string());
            Pos(row + 1, 0)
        }
        _ => {
            edited[n] = format!("{PLANTED_INDENT}{line}");
            Pos(row, end)
        }
    };
    let width = indent_width(&line[..line.len() - line.trim_start().len()]);
    let (line, content) = match ch {
        "\n" => (row + 1, String::new()),
        _ => (row, line.trim().to_string()),
    };
    Some(Planted {
        text: edited.join("\n"),
        at,
        line,
        content,
        width,
    })
}

/// The length of `text` in UTF-16 code units.
fn utf16_len(text: &str) -> u32 {
    text.chars().map(|c| c.len_utf16() as u32).sum()
}

/// J4: formatting a file already formatted, expecting no edits: the file is
/// formatted once untimed, its edits applied, and the timed request sent.
fn formatted_file(session: &mut Session<'_>, plan: &Plan) {
    let Some(spec) = offered(session, "J4") else {
        return;
    };
    let sites = session
        .facts
        .positions(Category::SourceFile, plan.positions);
    for round in 0..plan.rounds {
        for site in &sites {
            let outcome = formatted_at(session, spec, site);
            session.record(spec, spec.title, round, outcome);
        }
    }
}

fn formatted_at(session: &mut Session<'_>, spec: &Spec, site: &Site) -> (Outcome, Option<f64>) {
    let mut doc = match Doc::open(session, &site.file) {
        Ok(doc) => doc,
        Err(e) => return failed(&e),
    };
    let method = "textDocument/formatting";
    let params = json!({"textDocument": {"uri": doc.uri}, "options": options()});
    // The untimed send counts for the cached rule like any other.
    session.repeats(method, &doc.uri);
    let formatted = match session.request(method, params.clone()) {
        Ok(response) => match response.result {
            Ok(answer) => apply_edits(&doc.text, &edits(&answer)),
            Err(_) => return (Outcome::Error, None),
        },
        Err(e) => return failed(&e),
    };
    let Some(formatted) = formatted else {
        return (Outcome::Failed, None);
    };
    let outcome = match doc.replace(session, formatted) {
        Err(e) => failed(&e),
        Ok(_) => match send(session, &doc, method, params) {
            None => (Outcome::Cached, None),
            Some(response) => judge::judge(response, to_last_byte(spec), check::is_empty),
        },
    };
    doc.restore(session);
    outcome
}
