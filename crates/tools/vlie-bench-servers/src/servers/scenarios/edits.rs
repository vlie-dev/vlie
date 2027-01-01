// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Groups C and D: edits through `didChange` and the diagnostics that follow
//! them (ADR-0488 steps 2 and 3).
//!
//! Every edit goes through `textDocument/didChange` in the sync kind the
//! server advertises (REQ-3954), with ranges computed in UTF-16 from the text
//! the scenario tracks. Every diagnostics scenario reports the first
//! diagnostics message apart from the diagnostics that pass their check
//! (REQ-3957), and every scenario leaves its documents as it found them, so
//! later groups see the clone unchanged.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use serde_json::{Value, json};

use super::super::Plan;
use super::super::catalog::{self, Spec};
use super::super::session::{REQUEST_TIMEOUT, Session, file_uri, provider_options};
use super::requests::text::apply_edits;
use vlie_bench_harness::facts::check;
use vlie_bench_harness::facts::positions::{Category, Expected, Site};
use vlie_bench_harness::judge::{failed, failure, judge, judge_from, satisfies};
use vlie_bench_harness::lsp_client::{Message, Response};
use vlie_bench_harness::outcome::Outcome;

/// What C1 types into a method body, one keystroke per character.
const TYPED: &str = "int vlieBenchTyped = 42;";

/// The paces C1 types at, in milliseconds between keystrokes (REQ-3955).
const PACES: [u64; 3] = [10, 50, 150];

/// The pace C2 and C6 type at: about 80 words a minute.
const TYPING_PACE: u64 = 150;

/// How many characters of a member name C2 types back.
const COMPLETION_KEYSTROKES: usize = 3;

/// The statement D1 plants at a statement start: a type error on its line.
const PLANTED: &str = "int vlieBenchPlanted = \"text\"; ";

/// The statement C9 plants before it saves.
const SAVED: &str = "int vlieBenchSaved = \"text\"; ";

/// The parameter C3 and D2 add to a method, which breaks every call of it.
const ADDED_PARAMETER: &str = "int vlieBenchAdded";

/// The lines C7 pastes and C8 undoes.
const PASTE_LINES: usize = 2_000;

/// The edits C10 sends within one second.
const BURST_EDITS: usize = 100;

/// The most dependents C3 and D2 open and check, so one widely called method
/// doesn't open half the project.
const MAX_DEPENDENTS: usize = 20;

/// How long without a new push counts as a settled set of diagnostics.
const QUIET: Duration = Duration::from_secs(3);

/// The JSON-RPC codes a server answers a request with when the document
/// changed under it; the client asks again.
const RETRY_CODES: [i64; 2] = [-32801, -32802];

/// One scenario body, run once per round.
type Scenario = fn(&mut Session<'_>, &Plan, &'static Spec, usize);

/// Run group `group`'s scenarios.
pub(super) fn run(group: char, session: &mut Session<'_>, plan: &Plan) {
    let scenarios: &[(&str, Scenario)] = match group {
        'C' => &[
            ("C1", typing),
            ("C2", typing_with_completion),
            ("C3", signature_edit),
            ("C4", import_removed_and_added),
            ("C5", new_buffer),
            ("C6", typing_in_each_sync_kind),
            // C8 undoes C7's paste, so C7's body records both.
            ("C7", paste_and_undo),
            ("C9", save),
            ("C10", burst),
            ("C11", close_and_reopen),
        ],
        'D' => &[
            // D4 fixes D1's planted error, so D1's body records both.
            ("D1", body_edit),
            ("D2", signature_edit),
            ("D3", each_mode),
            ("D5", workspace_diagnostics),
        ],
        _ => &[],
    };
    for (id, scenario) in scenarios {
        let Some(spec) = catalog::find(id) else {
            continue;
        };
        if let Some(capability) = spec.capability
            && !session.offers(capability)
        {
            session.record(spec, spec.title, 0, (Outcome::NotOffered, None));
            continue;
        }
        for round in 0..plan.rounds {
            scenario(session, plan, spec, round);
        }
    }
}

// ---- C1, C6: typing timed to a syntax answer ----

/// C1: type a statement into method bodies at each pace, timing each
/// keystroke to the syntax answer that follows it, with processor time per
/// keystroke beside it (REQ-3955).
fn typing(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec, round: usize) {
    let Some(method) = syntax_method(session) else {
        session.record(spec, spec.title, round, (Outcome::NotOffered, None));
        return;
    };
    let full = change_kind(&session.capabilities) == 1;
    for site in session
        .facts
        .positions(Category::UnqualifiedName, plan.positions)
    {
        for pace in PACES {
            let figure = format!("typing a method body at {pace} ms per keystroke");
            let cpu = format!("processor time per keystroke at {pace} ms");
            let typing = Typing {
                pace,
                full,
                method,
                figure: &figure,
                cpu_figure: Some(&cpu),
            };
            type_at(session, spec, round, &site, typing);
        }
    }
}

/// C6: type into the largest file once in each sync kind the server
/// advertises (REQ-3954); each kind's final answer must equal a fresh open's.
fn typing_in_each_sync_kind(
    session: &mut Session<'_>,
    _plan: &Plan,
    spec: &'static Spec,
    round: usize,
) {
    let Some(method) = syntax_method(session) else {
        session.record(spec, spec.title, round, (Outcome::NotOffered, None));
        return;
    };
    let facts = session.facts;
    let Some(largest) = facts.largest_file(u32::MAX) else {
        return;
    };
    let in_largest: Vec<Site> = facts
        .positions(Category::UnqualifiedName, usize::MAX)
        .into_iter()
        .filter(|s| s.file == largest.file)
        .collect();
    let Some(site) = in_largest.get(in_largest.len() / 2) else {
        return;
    };
    for full in sync_kinds(change_kind(&session.capabilities)) {
        let figure = format!(
            "typing in the largest file, {} sync",
            if full { "full" } else { "incremental" }
        );
        let typing = Typing {
            pace: TYPING_PACE,
            full,
            method,
            figure: &figure,
            cpu_figure: None,
        };
        type_at(session, spec, round, site, typing);
    }
}

/// How one typing run types and what it records.
#[derive(Copy, Clone)]
struct Typing<'a> {
    /// Milliseconds between two keystrokes.
    pace: u64,
    /// Whether each edit sends the whole text.
    full: bool,
    /// The syntax request that follows each keystroke.
    method: &'a str,
    /// The latency figure.
    figure: &'a str,
    /// The processor-time figure, where the scenario records one.
    cpu_figure: Option<&'a str>,
}

/// Type [`TYPED`] at `site`, one `didChange` per character `pace` ms apart,
/// each followed by a syntax request sent without waiting, as an editor
/// does. Each keystroke's sample runs from its `didChange` to its answer's
/// first byte; the last answer must equal a fresh open's of the same text.
fn type_at(
    session: &mut Session<'_>,
    spec: &'static Spec,
    round: usize,
    site: &Site,
    typing: Typing<'_>,
) {
    let Typing {
        pace,
        full,
        method,
        figure,
        cpu_figure,
    } = typing;
    let mut doc = match Doc::open(session, &site.file, full) {
        Ok(doc) => doc,
        Err(e) => return session.record(spec, figure, round, failed(&e)),
    };
    let Some(mut at) = offset_at(&doc.text, site.position.line(), site.position.character()) else {
        return session.record(spec, figure, round, (Outcome::NoSite, None));
    };
    let started = Instant::now();
    let mut pending = Vec::new();
    for ch in TYPED.chars() {
        let changes = doc.edit(at, at, &ch.to_string());
        at += ch.len_utf8();
        let edited = match session.client.change(&doc.uri, changes) {
            Ok(at) => at,
            Err(e) => {
                session.record(spec, figure, round, failed(&e));
                return;
            }
        };
        let id = session
            .client
            .send_request(method, json!({"textDocument": {"uri": doc.uri}}));
        pending.push((id, edited));
        sleep_until(edited + Duration::from_millis(pace));
    }
    let mut samples = Vec::new();
    let mut last = None;
    for (id, edited) in pending {
        let response = id.and_then(|id| session.client.wait_response(id, REQUEST_TIMEOUT));
        if let Ok(Response {
            result: Ok(answer), ..
        }) = &response
        {
            last = Some(normalized(answer));
        }
        samples.push(judge_from(response, edited, |a| check::list_count(a) > 0));
    }
    let ended = Instant::now();
    // The last answer is the sampled one: it must equal a fresh open's.
    if let Some(sample) = samples.last_mut()
        && sample.0 == Outcome::Passed
    {
        match fresh_answer(session, &mut doc, method) {
            Ok(fresh) if Some(&fresh) == last.as_ref() => {}
            Ok(_) => *sample = (Outcome::Failed, None),
            Err(outcome) => *sample = (outcome, None),
        }
    }
    let keystrokes = samples.len();
    for sample in samples {
        session.record(spec, figure, round, sample);
    }
    if let Some(cpu_figure) = cpu_figure {
        // The sampler reads every 100 ms, so wait for a reading past the end.
        std::thread::sleep(Duration::from_millis(150));
        if let Some(cpu) = session.cpu_between(started, ended) {
            let per = cpu / keystrokes.max(1) as f64;
            session.record(spec, cpu_figure, round, (Outcome::Passed, Some(per)));
        }
    }
    let _ = doc.restore(session);
}

// ---- C2: typing with completion ----

/// C2: delete a member name after its `.` and type it back, asking for
/// completion after each keystroke; the member must be offered at each
/// typed prefix.
fn typing_with_completion(
    session: &mut Session<'_>,
    plan: &Plan,
    spec: &'static Spec,
    round: usize,
) {
    let full = change_kind(&session.capabilities) == 1;
    for site in session
        .facts
        .positions(Category::MemberSelect, plan.positions)
    {
        let mut doc = match Doc::open(session, &site.file, full) {
            Ok(doc) => doc,
            Err(e) => {
                session.record(spec, spec.title, round, failed(&e));
                continue;
            }
        };
        let named = offset_at(&doc.text, site.position.line(), site.position.character())
            .map(|start| (start, identifier_at(&doc.text, start).to_string()))
            .filter(|(_, name)| !name.is_empty());
        let Some((start, name)) = named else {
            session.record(spec, spec.title, round, (Outcome::NoSite, None));
            continue;
        };
        let changes = doc.edit(start, start + name.len(), "");
        if let Err(e) = session.client.change(&doc.uri, changes) {
            session.record(spec, spec.title, round, failed(&e));
            return;
        }
        let started = Instant::now();
        let mut at = start;
        let mut character = site.position.character();
        let typed: Vec<char> = name.chars().take(COMPLETION_KEYSTROKES).collect();
        for ch in &typed {
            let changes = doc.edit(at, at, &ch.to_string());
            at += ch.len_utf8();
            character += ch.len_utf16() as u32;
            let edited = match session.client.change(&doc.uri, changes) {
                Ok(at) => at,
                Err(e) => {
                    session.record(spec, spec.title, round, failed(&e));
                    return;
                }
            };
            let response = session.request(
                "textDocument/completion",
                json!({
                    "textDocument": {"uri": doc.uri},
                    "position": {"line": site.position.line(), "character": character},
                    "context": {"triggerKind": 1},
                }),
            );
            let sample = judge_from(response, edited, |a| {
                satisfies("textDocument/completion", &site.expected, a)
            });
            session.record(spec, spec.title, round, sample);
            sleep_until(edited + Duration::from_millis(TYPING_PACE));
        }
        let ended = Instant::now();
        std::thread::sleep(Duration::from_millis(150));
        if let Some(cpu) = session.cpu_between(started, ended) {
            let per = cpu / typed.len().max(1) as f64;
            session.record(
                spec,
                "processor time per keystroke",
                round,
                (Outcome::Passed, Some(per)),
            );
        }
        let _ = doc.restore(session);
    }
}

// ---- C3, D2: a signature edit and every dependent ----

/// C3 and D2: add a parameter to a method the project calls whose every call
/// javac then rejects (REQ-3994), and time the errors at every call in every
/// dependent file (REQ-3956); then restore the method and wait for the
/// errors to clear.
fn signature_edit(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec, round: usize) {
    let facts = session.facts;
    let full = change_kind(&session.capabilities) == 1;
    let mode = default_mode(session);
    for site in facts.positions(Category::SignatureEdit, plan.positions) {
        let Expected::Callers(calls) = &site.expected else {
            continue;
        };
        let dependents: Vec<PathBuf> = facts
            .signature_edit_dependents(&site)
            .into_iter()
            .take(MAX_DEPENDENTS)
            .collect();
        if dependents.is_empty() {
            session.record(spec, spec.title, round, (Outcome::NoSite, None));
            continue;
        }
        let opened = open_all(session, &dependents);
        let mut doc = match Doc::open(session, &site.file, full) {
            Ok(doc) => doc,
            Err(e) => {
                session.record(spec, spec.title, round, failed(&e));
                continue;
            }
        };
        let Some(insert) = parameter_insertion(&doc.text, site.position) else {
            session.record(spec, spec.title, round, (Outcome::NoSite, None));
            continue;
        };
        let call_lines = |file: &Path| -> Vec<u32> {
            calls
                .iter()
                .filter(|c| c.file == file)
                .map(|c| c.range.start().line())
                .collect()
        };
        let broken = |doc: &Doc, session: &Session<'_>| -> Vec<Watch> {
            dependents
                .iter()
                .map(|file| {
                    let lines = call_lines(file);
                    let uri = file_uri(file);
                    let version = (uri == doc.uri)
                        .then(|| session.client.version(&uri))
                        .flatten();
                    Watch::new(uri, version, move |a| {
                        lines.iter().all(|l| check::error_on_line(a, *l))
                    })
                })
                .collect()
        };
        let changes = doc.edit(insert.0, insert.0, &insert.1);
        let sent = match session.client.change(&doc.uri, changes) {
            Ok(at) => at,
            Err(e) => {
                session.record(spec, spec.title, round, failed(&e));
                return;
            }
        };
        let watches = broken(&doc, session);
        let waited = await_diagnostics(session, mode, &watches, sent);
        record_waited(session, spec, round, "", &waited);
        // Restore, then wait untimed for the calls' errors to clear, so the
        // next sample starts from a clean project.
        let Ok(Some(sent)) = doc.restore(session) else {
            continue;
        };
        let cleared: Vec<Watch> = dependents
            .iter()
            .map(|file| {
                let lines = call_lines(file);
                Watch::new(file_uri(file), None, move |a| {
                    !lines.iter().any(|l| check::error_on_line(a, *l))
                })
            })
            .collect();
        let _ = await_diagnostics(session, mode, &cleared, sent);
        close_all(session, &opened);
    }
}

/// Where adding [`ADDED_PARAMETER`] to the method whose name starts at
/// `name` goes, and the text to insert: just after its `(`, with a comma
/// when it already has parameters.
fn parameter_insertion(
    text: &str,
    name: vlie_bench_harness::facts::schema::Pos,
) -> Option<(usize, String)> {
    let start = offset_at(text, name.line(), name.character())?;
    let paren = start + text[start..].find('(')?;
    let after = paren + 1;
    let empty = text[after..].trim_start().starts_with(')');
    let insert = if empty {
        ADDED_PARAMETER.to_string()
    } else {
        format!("{ADDED_PARAMETER}, ")
    };
    Some((after, insert))
}

// ---- C4: an import removed and added back ----

/// C4: remove a single-type import, expecting an error at each use of its
/// type, then add it back, expecting the errors gone.
fn import_removed_and_added(
    session: &mut Session<'_>,
    plan: &Plan,
    spec: &'static Spec,
    round: usize,
) {
    let facts = session.facts;
    let full = change_kind(&session.capabilities) == 1;
    let mode = default_mode(session);
    for site in facts.positions(Category::ImportedType, plan.positions) {
        let uses: Vec<u32> = facts
            .removed_import_errors(&site)
            .iter()
            .map(|l| l.range.start().line())
            .collect();
        if uses.is_empty() {
            session.record(spec, spec.title, round, (Outcome::NoSite, None));
            continue;
        }
        let mut doc = match Doc::open(session, &site.file, full) {
            Ok(doc) => doc,
            Err(e) => {
                session.record(spec, spec.title, round, failed(&e));
                continue;
            }
        };
        let Some((start, end)) = line_span(&doc.text, site.position.line()) else {
            session.record(spec, spec.title, round, (Outcome::NoSite, None));
            continue;
        };
        // The line is emptied, not deleted, so every use keeps its line.
        let changes = doc.edit(start, end, "");
        let sent = match session.client.change(&doc.uri, changes) {
            Ok(at) => at,
            Err(e) => {
                session.record(spec, spec.title, round, failed(&e));
                return;
            }
        };
        let version = session.client.version(&doc.uri);
        let lines = uses.clone();
        let watch = Watch::new(doc.uri.clone(), version, move |a| {
            lines.iter().all(|l| check::error_on_line(a, *l))
        });
        let waited = await_diagnostics(session, mode, &[watch], sent);
        record_waited(session, spec, round, "import removed, ", &waited);
        let sent = match doc.restore(session) {
            Ok(Some(sent)) => sent,
            Ok(None) => continue,
            Err(e) => {
                let added = "import added back, correct diagnostics";
                session.record(spec, added, round, failed(&e));
                return;
            }
        };
        let version = session.client.version(&doc.uri);
        let watch = Watch::new(doc.uri.clone(), version, move |a| {
            !uses.iter().any(|l| check::error_on_line(a, *l))
        });
        let waited = await_diagnostics(session, mode, &[watch], sent);
        record_waited(session, spec, round, "import added back, ", &waited);
    }
}

// ---- C5: a new buffer ----

/// The line of a new buffer that names an existing type, which must resolve.
const NEW_BUFFER_USE_LINE: u32 = 2;

/// The line of a new buffer that holds its planted error.
const NEW_BUFFER_ERROR_LINE: u32 = 3;

/// C5: open a buffer that isn't on disk, beside a project type it uses,
/// with a planted error; the error must be reported and the use must not.
fn new_buffer(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec, round: usize) {
    let mode = default_mode(session);
    let sites = session
        .facts
        .positions(Category::TopLevelType, plan.positions);
    for (i, site) in sites.iter().enumerate() {
        let Expected::Target(target) = &site.expected else {
            continue;
        };
        let existing = match std::fs::read_to_string(&site.file) {
            Ok(text) => text,
            Err(e) => {
                session.record(spec, spec.title, round, failed(&e.into()));
                continue;
            }
        };
        let Some(dir) = site.file.parent() else {
            continue;
        };
        let name = format!("VlieBenchNew{round}x{i}");
        let uri = format!("{}/{name}.java", file_uri(dir));
        let text = new_buffer_text(&existing, &name, &target.name);
        let opened = match session.client.open(&uri, "java", &text) {
            Ok(at) => at,
            Err(e) => {
                session.record(spec, spec.title, round, failed(&e));
                return;
            }
        };
        let watch = Watch::new(uri.clone(), Some(1), |a| {
            check::error_on_line(a, NEW_BUFFER_ERROR_LINE)
                && !check::error_on_line(a, NEW_BUFFER_USE_LINE)
        });
        let waited = await_diagnostics(session, mode, &[watch], opened);
        record_waited(session, spec, round, "", &waited);
        let _ = session.client.close(&uri);
    }
}

/// A new class `name` in the package `existing` declares, using the type
/// `used` on [`NEW_BUFFER_USE_LINE`] and with a type error on
/// [`NEW_BUFFER_ERROR_LINE`].
fn new_buffer_text(existing: &str, name: &str, used: &str) -> String {
    let package = existing
        .lines()
        .find_map(|l| l.trim().strip_prefix("package "))
        .map(|p| format!("package {};", p.trim_end_matches(';').trim()))
        .unwrap_or_default();
    format!(
        "{package}\nclass {name} {{\n    {used} vlieBenchUse;\n    int vlieBenchError = \"text\";\n}}\n"
    )
}

// ---- C7, C8: a 2,000-line paste and its undo ----

/// C7 and C8: paste [`PASTE_LINES`] lines copied from other project files
/// before a class body's closing brace, then undo the paste. The paste's
/// errors must equal a fresh open's of the pasted text, and the undo's must
/// equal a fresh open's of the original.
fn paste_and_undo(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec, round: usize) {
    let Some(undo) = catalog::find("C8") else {
        return;
    };
    let facts = session.facts;
    let full = change_kind(&session.capabilities) == 1;
    let mode = default_mode(session);
    let scenarios = [spec, undo];
    for site in facts.positions(Category::OverrideSite, plan.positions) {
        let mut doc = match Doc::open(session, &site.file, full) {
            Ok(doc) => doc,
            Err(e) => {
                record_each(session, &scenarios, round, failed(&e));
                continue;
            }
        };
        let Some(at) = offset_at(&doc.text, site.position.line(), site.position.character()) else {
            record_each(session, &scenarios, round, (Outcome::NoSite, None));
            continue;
        };
        let block = paste_source(facts, &site.file);
        let original = doc.text.clone();
        let mut pasted = original.clone();
        pasted.insert_str(at, &block);
        // The references: fresh opens of the pasted and of the original text.
        let after_paste = settled_errors(session, mode, &mut doc, &pasted);
        let before = settled_errors(session, mode, &mut doc, &original);
        let (after_paste, before) = match (after_paste, before) {
            (Ok(after_paste), Ok(before)) => (after_paste, before),
            (Err(outcome), _) | (_, Err(outcome)) => {
                record_each(session, &scenarios, round, (outcome, None));
                continue;
            }
        };
        let steps = [(&pasted, after_paste), (&original, before)];
        for (i, (text, expected)) in steps.into_iter().enumerate() {
            let changes = doc.replace_all(text);
            let sent = match session.client.change(&doc.uri, changes) {
                Ok(at) => at,
                Err(e) => {
                    record_each(session, &scenarios[i..], round, failed(&e));
                    return;
                }
            };
            let version = session.client.version(&doc.uri);
            let watch = Watch::new(doc.uri.clone(), version, move |a| {
                error_lines(a) == expected
            });
            let waited = await_diagnostics(session, mode, &[watch], sent);
            record_waited(session, scenarios[i], round, "", &waited);
        }
    }
}

/// The block C7 pastes into `target`: whole lines of other files' type
/// bodies, in path order.
fn paste_source(facts: &vlie_bench_harness::facts::Facts, target: &Path) -> String {
    let mut sources = Vec::new();
    let mut lines = 0;
    for site in facts.positions(Category::SourceFile, usize::MAX) {
        if site.file == target || lines >= PASTE_LINES {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(&site.file) {
            lines += text.lines().count();
            sources.push(text);
        }
    }
    let sources: Vec<&str> = sources.iter().map(String::as_str).collect();
    paste_block(&sources, PASTE_LINES)
}

/// Exactly `count` lines taken from the type bodies of `sources`, in order:
/// each source's lines after its first line ending in `{`, up to the brace
/// that closes it, with the braces the cut leaves open closed, so the block
/// pastes into a class body with balanced braces. Blank lines pad the block
/// when the sources run out.
fn paste_block(sources: &[&str], count: usize) -> String {
    let mut out: Vec<String> = Vec::with_capacity(count);
    for source in sources {
        let body = source
            .lines()
            .skip_while(|l| !l.trim_end().ends_with('{'))
            .skip(1);
        let mut depth: i64 = 0;
        for line in body {
            let after = depth + braces(line);
            if after < 0 || out.len() + 1 + after.max(0) as usize > count {
                break;
            }
            depth = after;
            out.push(line.to_string());
        }
        out.extend((0..depth).map(|_| "}".to_string()));
        if out.len() >= count {
            break;
        }
    }
    out.resize(count, String::new());
    let mut block = out.join("\n");
    block.push('\n');
    block
}

/// The opening braces of `line` less its closing ones.
fn braces(line: &str) -> i64 {
    line.chars().fold(0, |n, c| match c {
        '{' => n + 1,
        '}' => n - 1,
        _ => n,
    })
}

/// Reopen `doc` with `text` and return the error lines its diagnostics
/// settle on, the reference a fresh open gives, or the outcome that kept
/// them from settling.
fn settled_errors(
    session: &mut Session<'_>,
    mode: Mode,
    doc: &mut Doc,
    text: &str,
) -> Result<BTreeSet<u32>, Outcome> {
    doc.text = text.to_string();
    let opened = doc.reopen(session).map_err(|e| failure(&e))?;
    match mode {
        Mode::Pull => {
            let deadline = opened + REQUEST_TIMEOUT;
            let mut last = None;
            while Instant::now() < deadline {
                let left = deadline.saturating_duration_since(Instant::now());
                let lines = pull(session, &doc.uri, left)?.as_ref().map(error_lines);
                match lines {
                    Some(lines) if Some(&lines) == last.as_ref() => return Ok(lines),
                    lines => last = lines,
                }
                std::thread::sleep(Duration::from_millis(300));
            }
            Err(Outcome::Timeout)
        }
        Mode::Push => {
            let deadline = opened + REQUEST_TIMEOUT;
            let mut last = None;
            loop {
                let wait = if last.is_some() {
                    QUIET
                } else {
                    deadline.saturating_duration_since(Instant::now())
                };
                match next_push(session, &doc.uri, opened, wait) {
                    Ok(params) => last = Some(error_lines(&params)),
                    Err(Outcome::Timeout) => return last.ok_or(Outcome::Timeout),
                    Err(outcome) => return Err(outcome),
                }
                if Instant::now() > deadline {
                    return last.ok_or(Outcome::Timeout);
                }
            }
        }
    }
}

// ---- C9: save ----

/// C9: plant an error, write the file and send `didSave` where the server
/// asks for it, timing the diagnostics that follow; `willSaveWaitUntil`,
/// where offered, is timed to its edits, which are applied.
fn save(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec, round: usize) {
    let Some(include_text) = save_options(&session.capabilities) else {
        session.record(spec, spec.title, round, (Outcome::NotOffered, None));
        return;
    };
    let will_save = will_save_wait_until(&session.capabilities);
    let full = change_kind(&session.capabilities) == 1;
    let mode = default_mode(session);
    for site in session
        .facts
        .positions(Category::UnqualifiedName, plan.positions)
    {
        let mut doc = match Doc::open(session, &site.file, full) {
            Ok(doc) => doc,
            Err(e) => {
                session.record(spec, spec.title, round, failed(&e));
                continue;
            }
        };
        let Some(at) = offset_at(&doc.text, site.position.line(), site.position.character()) else {
            session.record(spec, spec.title, round, (Outcome::NoSite, None));
            continue;
        };
        let line = site.position.line();
        let changes = doc.edit(at, at, SAVED);
        let sent = match session.client.change(&doc.uri, changes) {
            Ok(at) => at,
            Err(e) => {
                session.record(spec, spec.title, round, failed(&e));
                return;
            }
        };
        let planted = |uri: &str| {
            Watch::new(uri.to_string(), None, move |a| {
                check::error_on_line(a, line)
            })
        };
        let _ = await_diagnostics(session, mode, &[planted(&doc.uri)], sent);
        if will_save {
            will_save_edits(session, spec, round, &mut doc);
        }
        let saved = std::fs::write(&doc.path, &doc.text)
            .map_err(anyhow::Error::from)
            .and_then(|()| did_save(session, &doc, include_text));
        match saved {
            Ok(saved) => {
                let waited = await_diagnostics(session, mode, &[planted(&doc.uri)], saved);
                record_waited(session, spec, round, "", &waited);
            }
            Err(e) => session.record(spec, spec.title, round, failed(&e)),
        }
        // Restore the text, on disk and in the server, and wait for the
        // planted error to clear.
        let _ = std::fs::write(&doc.path, &doc.original);
        if let Ok(Some(sent)) = doc.restore(session) {
            let _ = did_save(session, &doc, include_text);
            let clear = Watch::new(doc.uri.clone(), None, move |a| {
                !check::error_on_line(a, line)
            });
            let _ = await_diagnostics(session, mode, &[clear], sent);
        }
    }
}

/// Send `willSaveWaitUntil` for `doc`, time it to its answer, and apply
/// the edits it returns through `didChange`.
fn will_save_edits(session: &mut Session<'_>, spec: &'static Spec, round: usize, doc: &mut Doc) {
    let response = session.request(
        "textDocument/willSaveWaitUntil",
        json!({"textDocument": {"uri": doc.uri}, "reason": 1}),
    );
    let edits = match &response {
        Ok(Response {
            result: Ok(Value::Array(edits)),
            ..
        }) => Some(edits.clone()),
        _ => None,
    };
    let sample = judge(response, false, |a| a.is_null() || a.is_array());
    session.record(spec, "willSaveWaitUntil answer", round, sample);
    if let Some(edited) = edits.and_then(|e| apply_edits(&doc.text, &e))
        && edited != doc.text
    {
        let changes = doc.replace_all(&edited);
        let _ = session.client.change(&doc.uri, changes);
    }
}

fn did_save(session: &mut Session<'_>, doc: &Doc, include_text: bool) -> Result<Instant> {
    let mut params = json!({"textDocument": {"uri": doc.uri}});
    if include_text {
        params["text"] = json!(doc.text);
    }
    session.client.notify("textDocument/didSave", params)
}

// ---- C10: an edit burst ----

/// C10: send [`BURST_EDITS`] keystrokes within one second, then one syntax
/// request, timed from the first edit; the answer must equal a fresh open's.
fn burst(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec, round: usize) {
    let Some(method) = syntax_method(session) else {
        session.record(spec, spec.title, round, (Outcome::NotOffered, None));
        return;
    };
    let full = change_kind(&session.capabilities) == 1;
    let pace = Duration::from_secs(1) / BURST_EDITS as u32;
    let typed: String = "vlieBenchBurst += 1; "
        .chars()
        .cycle()
        .take(BURST_EDITS)
        .collect();
    for site in session
        .facts
        .positions(Category::UnqualifiedName, plan.positions)
    {
        let mut doc = match Doc::open(session, &site.file, full) {
            Ok(doc) => doc,
            Err(e) => {
                session.record(spec, spec.title, round, failed(&e));
                continue;
            }
        };
        let Some(mut at) = offset_at(&doc.text, site.position.line(), site.position.character())
        else {
            session.record(spec, spec.title, round, (Outcome::NoSite, None));
            continue;
        };
        let mut first = None;
        for (i, ch) in (1u32..).zip(typed.chars()) {
            let changes = doc.edit(at, at, &ch.to_string());
            at += ch.len_utf8();
            let edited = match session.client.change(&doc.uri, changes) {
                Ok(at) => at,
                Err(e) => {
                    session.record(spec, spec.title, round, failed(&e));
                    return;
                }
            };
            let first = *first.get_or_insert(edited);
            sleep_until(first + pace * i);
        }
        let Some(first) = first else {
            continue;
        };
        let response = session.request(method, json!({"textDocument": {"uri": doc.uri}}));
        let answer = match &response {
            Ok(Response {
                result: Ok(answer), ..
            }) => Some(normalized(answer)),
            _ => None,
        };
        let mut sample = judge_from(response, first, |a| check::list_count(a) > 0);
        if sample.0 == Outcome::Passed {
            match fresh_answer(session, &mut doc, method) {
                Ok(fresh) if Some(&fresh) == answer.as_ref() => {}
                Ok(_) => sample = (Outcome::Failed, None),
                Err(outcome) => sample = (outcome, None),
            }
        }
        session.record(spec, spec.title, round, sample);
        let _ = doc.restore(session);
    }
}

// ---- C11: close and reopen ----

/// C11: close a file and open it again, timed from `didOpen` to a document
/// symbol answer that lists its names.
fn close_and_reopen(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec, round: usize) {
    if !session.offers("documentSymbolProvider") {
        session.record(spec, spec.title, round, (Outcome::NotOffered, None));
        return;
    }
    for site in session
        .facts
        .positions(Category::SourceFile, plan.positions)
    {
        let opened = session.open(&site.file).and_then(|uri| {
            let text = std::fs::read_to_string(&site.file)?;
            Ok((uri, text))
        });
        let (uri, text) = match opened {
            Ok(opened) => opened,
            Err(e) => {
                session.record(spec, spec.title, round, failed(&e));
                continue;
            }
        };
        let _ = session.client.close(&uri);
        let opened = match session.client.open(&uri, "java", &text) {
            Ok(at) => at,
            Err(e) => {
                session.record(spec, spec.title, round, failed(&e));
                return;
            }
        };
        let response = session.request(
            "textDocument/documentSymbol",
            json!({"textDocument": {"uri": uri}}),
        );
        let sample = judge_from(response, opened, |a| {
            satisfies("textDocument/documentSymbol", &site.expected, a)
        });
        session.record(spec, spec.title, round, sample);
    }
}

// ---- D1, D3, D4: a body edit and its fix ----

/// D1 and D4: plant a type error in a method body, timing its diagnostics,
/// then remove it, timing the diagnostics that return to javac's for the
/// file.
fn body_edit(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec, round: usize) {
    let Some(fixed) = catalog::find("D4") else {
        return;
    };
    let mode = default_mode(session);
    for site in session
        .facts
        .positions(Category::UnqualifiedName, plan.positions)
    {
        if plant_and_fix(session, spec, Some(fixed), round, &site, mode, "").is_none() {
            return;
        }
    }
}

/// D3: the D1 edit timed in each diagnostic mode the server offers: pull
/// where it advertises `diagnosticProvider`, push where it has pushed.
fn each_mode(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec, round: usize) {
    let mut modes = Vec::new();
    if session.offers("diagnosticProvider") {
        modes.push((Mode::Pull, "pull, "));
    }
    if !session.offers("diagnosticProvider") || has_pushed(session) {
        modes.push((Mode::Push, "push, "));
    }
    for site in session
        .facts
        .positions(Category::UnqualifiedName, plan.positions)
    {
        for (mode, prefix) in &modes {
            if plant_and_fix(session, spec, None, round, &site, *mode, prefix).is_none() {
                return;
            }
        }
    }
}

/// Plant [`PLANTED`] at `site`, recording its diagnostics under `spec`,
/// then remove it, recording the fix under `fixed` when given and waiting
/// for it untimed otherwise. `None` when the server is gone.
fn plant_and_fix(
    session: &mut Session<'_>,
    spec: &'static Spec,
    fixed: Option<&'static Spec>,
    round: usize,
    site: &Site,
    mode: Mode,
    prefix: &str,
) -> Option<()> {
    let full = change_kind(&session.capabilities) == 1;
    let scenarios: Vec<&'static Spec> = std::iter::once(spec).chain(fixed).collect();
    let mut doc = match Doc::open(session, &site.file, full) {
        Ok(doc) => doc,
        Err(e) => {
            record_each(session, &scenarios, round, failed(&e));
            return Some(());
        }
    };
    let Some(at) = offset_at(&doc.text, site.position.line(), site.position.character()) else {
        record_each(session, &scenarios, round, (Outcome::NoSite, None));
        return Some(());
    };
    let line = site.position.line();
    let changes = doc.edit(at, at, PLANTED);
    let sent = match session.client.change(&doc.uri, changes) {
        Ok(at) => at,
        Err(e) => {
            record_each(session, &scenarios, round, failed(&e));
            return None;
        }
    };
    let version = session.client.version(&doc.uri);
    let watch = Watch::new(doc.uri.clone(), version, move |a| {
        check::error_on_line(a, line)
    });
    let waited = await_diagnostics(session, mode, &[watch], sent);
    record_waited(session, spec, round, prefix, &waited);
    let sent = match doc.restore(session) {
        Ok(sent) => sent?,
        Err(e) => {
            record_each(session, &scenarios[1..], round, failed(&e));
            return None;
        }
    };
    let version = session.client.version(&doc.uri);
    let javac: BTreeSet<u32> = session.facts.error_lines(&doc.path).into_iter().collect();
    let watch = Watch::new(doc.uri.clone(), version, move |a| error_lines(a) == javac);
    let waited = await_diagnostics(session, mode, &[watch], sent);
    if let Some(fixed) = fixed {
        record_waited(session, fixed, round, prefix, &waited);
    }
    Some(())
}

// ---- D5: workspace diagnostics ----

/// D5: one `workspace/diagnostic` request, timed to its first and its last
/// byte; the report must hold the planted file's error.
fn workspace_diagnostics(
    session: &mut Session<'_>,
    _plan: &Plan,
    spec: &'static Spec,
    round: usize,
) {
    let offered =
        offers_workspace_diagnostics(&session.capabilities, session.client.notifications());
    if !offered {
        session.record(spec, spec.title, round, (Outcome::NotOffered, None));
        return;
    }
    let (first, correct) =
        match session.request("workspace/diagnostic", json!({"previousResultIds": []})) {
            Ok(response) => (
                judge(Ok(response.clone()), false, |a| !a.is_null()),
                judge(Ok(response), true, planted_reported),
            ),
            Err(error) => (failed(&error), failed(&error)),
        };
    session.record(spec, "first diagnostics message", round, first);
    session.record(spec, "correct diagnostics", round, correct);
}

/// Whether the diagnostic provider takes `workspace/diagnostic`, as the
/// `initialize` answer or a later registration among `messages` says
/// (REQ-3990).
fn offers_workspace_diagnostics(capabilities: &Value, messages: &[Message]) -> bool {
    provider_options(capabilities, messages, "diagnosticProvider")["workspaceDiagnostics"]
        .as_bool()
        .unwrap_or(false)
}

/// Whether a workspace report holds an error for the file the milestones
/// planted.
fn planted_reported(answer: &Value) -> bool {
    let planted = format!("/{}.java", super::super::milestones::PLANTED);
    answer["items"].as_array().is_some_and(|items| {
        items.iter().any(|item| {
            item["uri"].as_str().is_some_and(|u| u.ends_with(&planted))
                && check::error_count(item) > 0
        })
    })
}

// ---- Documents and their edits ----

/// An open document a scenario edits, with the text the server holds.
struct Doc {
    uri: String,
    path: PathBuf,
    /// The text the server holds, after every change sent.
    text: String,
    /// The text before the scenario, which [`Doc::restore`] puts back.
    original: String,
    /// Whether changes carry the whole text, for a server whose sync kind is
    /// full.
    full: bool,
}

impl Doc {
    /// Open `path` unless it's open, reading the text the server holds from
    /// disk: every scenario restores what it edits.
    fn open(session: &mut Session<'_>, path: &Path, full: bool) -> Result<Doc> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let uri = session.open(path)?;
        Ok(Doc {
            uri,
            path: path.to_path_buf(),
            original: text.clone(),
            text,
            full,
        })
    }

    /// Replace the bytes `start..end` with `insert`, returning the
    /// `contentChanges` that say so.
    fn edit(&mut self, start: usize, end: usize, insert: &str) -> Value {
        let change = if self.full {
            None
        } else {
            Some(json!({
                "range": {
                    "start": position_json(&self.text, start),
                    "end": position_json(&self.text, end),
                },
                "text": insert,
            }))
        };
        self.text.replace_range(start..end, insert);
        json!([change.unwrap_or_else(|| json!({"text": self.text}))])
    }

    /// Change the whole text to `new`, as one range over what differs.
    fn replace_all(&mut self, new: &str) -> Value {
        let (start, old_end, new_end) = differing(&self.text, new);
        let insert = new[start..new_end].to_string();
        self.edit(start, old_end, &insert)
    }

    /// Put the original text back through `didChange`, returning when the
    /// change went out, or `None` when nothing had changed.
    fn restore(&mut self, session: &mut Session<'_>) -> Result<Option<Instant>> {
        if self.text == self.original {
            return Ok(None);
        }
        let original = self.original.clone();
        let changes = self.replace_all(&original);
        session.client.change(&self.uri, changes).map(Some)
    }

    /// Close the document and open it again with its current text, as a
    /// fresh open of that text.
    fn reopen(&mut self, session: &mut Session<'_>) -> Result<Instant> {
        session.client.close(&self.uri)?;
        session.client.open(&self.uri, "java", &self.text)
    }
}

/// The byte offset of the 0-based `line` and UTF-16 `character` in `text`,
/// or `None` past its end; a character past the line's end is the line's
/// end.
fn offset_at(text: &str, line: u32, character: u32) -> Option<usize> {
    let mut start = 0;
    for _ in 0..line {
        start += text[start..].find('\n')? + 1;
    }
    let mut units = 0;
    for (i, ch) in text[start..].char_indices() {
        if units >= character || ch == '\n' || ch == '\r' {
            return Some(start + i);
        }
        units += ch.len_utf16() as u32;
    }
    Some(text.len())
}

/// The 0-based line and UTF-16 character of byte `offset` in `text`.
fn position_at(text: &str, offset: usize) -> (u32, u32) {
    let before = &text[..offset];
    let line = before.matches('\n').count() as u32;
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    let character = before[start..].encode_utf16().count() as u32;
    (line, character)
}

fn position_json(text: &str, offset: usize) -> Value {
    let (line, character) = position_at(text, offset);
    json!({"line": line, "character": character})
}

/// Where `old` and `new` differ: the length of their common prefix, and
/// where the differing part ends in each, keeping a common suffix out. Every
/// bound is a character boundary in both.
fn differing(old: &str, new: &str) -> (usize, usize, usize) {
    let mut prefix = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !(old.is_char_boundary(prefix) && new.is_char_boundary(prefix)) {
        prefix -= 1;
    }
    let most = old.len().min(new.len()) - prefix;
    let mut suffix = old
        .bytes()
        .rev()
        .zip(new.bytes().rev())
        .take(most)
        .take_while(|(a, b)| a == b)
        .count();
    while !(old.is_char_boundary(old.len() - suffix) && new.is_char_boundary(new.len() - suffix)) {
        suffix -= 1;
    }
    (prefix, old.len() - suffix, new.len() - suffix)
}

/// The byte span of `line`'s text, without its line break.
fn line_span(text: &str, line: u32) -> Option<(usize, usize)> {
    let start = offset_at(text, line, 0)?;
    let end = offset_at(text, line, u32::MAX)?;
    Some((start, end))
}

/// The Java identifier starting at byte `at`.
fn identifier_at(text: &str, at: usize) -> &str {
    let rest = &text[at..];
    let end = rest
        .char_indices()
        .find(|(_, c)| !(c.is_alphanumeric() || *c == '_' || *c == '$'))
        .map_or(rest.len(), |(i, _)| i);
    &rest[..end]
}

// ---- Capabilities ----

/// The `TextDocumentSyncKind` the server advertises: 0 none, 1 full, 2
/// incremental, as a number or as the `change` of an options object.
fn change_kind(capabilities: &Value) -> u64 {
    match &capabilities["textDocumentSync"] {
        Value::Number(n) => n.as_u64().unwrap_or(0),
        Value::Object(o) => o.get("change").and_then(Value::as_u64).unwrap_or(0),
        _ => 0,
    }
}

/// The sync kinds C6 types in, as whether each sends the whole text: a
/// full server takes only whole texts, and an incremental one takes ranges
/// and, as LSP's change event allows, whole texts too.
fn sync_kinds(kind: u64) -> Vec<bool> {
    match kind {
        1 => vec![true],
        2 => vec![false, true],
        _ => Vec::new(),
    }
}

/// Whether the server asks for `didSave`, and if so whether with the text.
fn save_options(capabilities: &Value) -> Option<bool> {
    match &capabilities["textDocumentSync"]["save"] {
        Value::Bool(true) => Some(false),
        Value::Object(o) => Some(o.get("includeText").and_then(Value::as_bool) == Some(true)),
        _ => None,
    }
}

fn will_save_wait_until(capabilities: &Value) -> bool {
    capabilities["textDocumentSync"]["willSaveWaitUntil"].as_bool() == Some(true)
}

/// The syntax request C1, C6 and C10 time: folding ranges, else document
/// symbols.
fn syntax_method(session: &mut Session<'_>) -> Option<&'static str> {
    if session.offers("foldingRangeProvider") {
        Some("textDocument/foldingRange")
    } else if session.offers("documentSymbolProvider") {
        Some("textDocument/documentSymbol")
    } else {
        None
    }
}

/// An answer with its list in a stable order, so two equal answers compare
/// equal whatever order the server lists them in.
fn normalized(answer: &Value) -> Value {
    match answer {
        Value::Array(items) => {
            let mut items = items.clone();
            items.sort_by_cached_key(Value::to_string);
            Value::Array(items)
        }
        other => other.clone(),
    }
}

/// The answer to `method` after a fresh open of `doc`'s current text.
fn fresh_answer(session: &mut Session<'_>, doc: &mut Doc, method: &str) -> Result<Value, Outcome> {
    doc.reopen(session).map_err(|e| failure(&e))?;
    let response = session
        .request(method, json!({"textDocument": {"uri": doc.uri}}))
        .map_err(|e| failure(&e))?;
    match &response.result {
        Ok(answer) => Ok(normalized(answer)),
        Err(_) => Err(Outcome::Error),
    }
}

// ---- Diagnostics ----

/// How a server delivers diagnostics: the client pulls them, or the server
/// pushes them.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Mode {
    Pull,
    Push,
}

/// Pull where the server offers it, else wait for pushes.
fn default_mode(session: &mut Session<'_>) -> Mode {
    if session.offers("diagnosticProvider") {
        Mode::Pull
    } else {
        Mode::Push
    }
}

/// Whether the server has pushed diagnostics in this session.
fn has_pushed(session: &mut Session<'_>) -> bool {
    session
        .client
        .notifications()
        .iter()
        .any(|m| m.value["method"] == "textDocument/publishDiagnostics")
}

/// One file whose diagnostics a wait judges.
struct Watch {
    uri: String,
    /// The version just sent for an edited file; a push for an older one is
    /// stale (REQ-3946).
    version: Option<i32>,
    check: Box<dyn Fn(&Value) -> bool>,
}

impl Watch {
    fn new(uri: String, version: Option<i32>, check: impl Fn(&Value) -> bool + 'static) -> Self {
        Self {
            uri,
            version,
            check: Box::new(check),
        }
    }
}

/// What a wait for diagnostics saw: the first diagnostics message for any
/// watched file, and the instant every file's diagnostics passed their
/// check, or the outcome that ended the wait.
struct Waited {
    sent: Instant,
    first: Option<Instant>,
    correct: Result<Instant, Outcome>,
}

/// Wait up to [`REQUEST_TIMEOUT`] from `sent` for diagnostics that pass
/// every watch's check.
fn await_diagnostics(
    session: &mut Session<'_>,
    mode: Mode,
    watches: &[Watch],
    sent: Instant,
) -> Waited {
    let mut passed: Vec<Option<Instant>> = vec![None; watches.len()];
    let mut waited = Waited {
        sent,
        first: None,
        correct: Err(Outcome::Timeout),
    };
    let deadline = sent + REQUEST_TIMEOUT;
    let result = match mode {
        Mode::Pull => pull_until(session, watches, &mut passed, &mut waited.first, deadline),
        Mode::Push => push_until(session, watches, &mut passed, &mut waited.first, sent),
    };
    waited.correct = result.and_then(|()| {
        passed
            .iter()
            .copied()
            .collect::<Option<Vec<_>>>()
            .and_then(|all| all.into_iter().max())
            .ok_or(Outcome::Timeout)
    });
    waited
}

/// Pull every watched file not yet passing until all pass or `deadline`.
fn pull_until(
    session: &mut Session<'_>,
    watches: &[Watch],
    passed: &mut [Option<Instant>],
    first: &mut Option<Instant>,
    deadline: Instant,
) -> Result<(), Outcome> {
    while passed.iter().any(Option::is_none) {
        if Instant::now() > deadline {
            return Err(Outcome::Timeout);
        }
        for (watch, passed) in watches.iter().zip(passed.iter_mut()) {
            if passed.is_some() {
                continue;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            let response = session
                .client
                .request(
                    "textDocument/diagnostic",
                    json!({"textDocument": {"uri": watch.uri}}),
                    left,
                )
                .map_err(|e| failure(&e))?;
            match &response.result {
                Ok(answer) => {
                    first.get_or_insert(response.first);
                    if (watch.check)(answer) {
                        *passed = Some(response.first);
                    }
                }
                Err(error) if is_retry(error) => {}
                Err(_) => return Err(Outcome::Error),
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

/// Wait for pushes for the watched files until all pass or `deadline`. A
/// push for an older version than the watch's is `stale`.
fn push_until(
    session: &mut Session<'_>,
    watches: &[Watch],
    passed: &mut [Option<Instant>],
    first: &mut Option<Instant>,
    sent: Instant,
) -> Result<(), Outcome> {
    let deadline = sent + REQUEST_TIMEOUT;
    let uris: BTreeSet<String> = watches.iter().map(|w| w.uri.clone()).collect();
    while passed.iter().any(Option::is_none) {
        let left = deadline.saturating_duration_since(Instant::now());
        let message = session
            .client
            .wait_notification(left, |m| {
                m["method"] == "textDocument/publishDiagnostics"
                    && m["params"]["uri"]
                        .as_str()
                        .is_some_and(|u| uris.contains(u))
            })
            .map_err(|e| failure(&e))?;
        // A push that arrived before the edit answers an earlier one.
        if message.first < sent {
            continue;
        }
        let params = &message.value["params"];
        let Some(at) = watches
            .iter()
            .position(|w| params["uri"].as_str() == Some(w.uri.as_str()))
        else {
            continue;
        };
        let pushed = params["version"].as_i64();
        if let (Some(expected), Some(pushed)) = (watches[at].version, pushed)
            && pushed < i64::from(expected)
        {
            return Err(Outcome::Stale);
        }
        first.get_or_insert(message.first);
        if passed[at].is_none() && (watches[at].check)(params) {
            passed[at] = Some(message.first);
        }
    }
    Ok(())
}

/// The next push for `uri` that arrived after `since`, within `wait`.
fn next_push(
    session: &mut Session<'_>,
    uri: &str,
    since: Instant,
    wait: Duration,
) -> Result<Value, Outcome> {
    let deadline = Instant::now() + wait;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let message = session
            .client
            .wait_notification(left, |m| {
                m["method"] == "textDocument/publishDiagnostics" && m["params"]["uri"] == uri
            })
            .map_err(|e| failure(&e))?;
        if message.first >= since {
            return Ok(message.value["params"].clone());
        }
    }
}

/// One pull of `uri`'s diagnostics, answered within `limit`: the report, or
/// `None` when the server asked to be asked again.
fn pull(session: &mut Session<'_>, uri: &str, limit: Duration) -> Result<Option<Value>, Outcome> {
    let response = session
        .client
        .request(
            "textDocument/diagnostic",
            json!({"textDocument": {"uri": uri}}),
            limit,
        )
        .map_err(|e| failure(&e))?;
    match response.result {
        Ok(answer) => Ok(Some(answer)),
        Err(error) if is_retry(&error) => Ok(None),
        Err(_) => Err(Outcome::Error),
    }
}

fn is_retry(error: &Value) -> bool {
    error["code"]
        .as_i64()
        .is_some_and(|c| RETRY_CODES.contains(&c))
}

/// The diagnostics of a pull report or a push's params.
fn diagnostic_items(answer: &Value) -> &[Value] {
    answer
        .get("items")
        .or_else(|| answer.get("diagnostics"))
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// The 0-based lines errors (severity 1) start on.
fn error_lines(answer: &Value) -> BTreeSet<u32> {
    diagnostic_items(answer)
        .iter()
        .filter(|d| d["severity"].as_u64() == Some(1))
        .filter_map(|d| u32::try_from(d["range"]["start"]["line"].as_u64()?).ok())
        .collect()
}

/// Record `sample` under the title of each of `scenarios`, the ones one body
/// measures together: what kept the body from going on kept each of them from
/// being measured, and a scenario with no record at all reads as `no site`.
fn record_each(
    session: &mut Session<'_>,
    scenarios: &[&'static Spec],
    round: usize,
    sample: (Outcome, Option<f64>),
) {
    for scenario in scenarios {
        session.record(scenario, scenario.title, round, sample);
    }
}

/// Record a wait's two figures (REQ-3957): the first diagnostics message,
/// and the diagnostics that passed their check.
fn record_waited(
    session: &mut Session<'_>,
    spec: &'static Spec,
    round: usize,
    prefix: &str,
    waited: &Waited,
) {
    let seconds = |at: Instant| Some(at.saturating_duration_since(waited.sent).as_secs_f64());
    let first = match (waited.first, waited.correct) {
        (Some(at), _) => (Outcome::Passed, seconds(at)),
        (None, Err(outcome)) => (outcome, None),
        (None, Ok(at)) => (Outcome::Passed, seconds(at)),
    };
    let correct = match waited.correct {
        Ok(at) => (Outcome::Passed, seconds(at)),
        Err(outcome) => (outcome, None),
    };
    session.record(
        spec,
        &format!("{prefix}first diagnostics message"),
        round,
        first,
    );
    session.record(
        spec,
        &format!("{prefix}correct diagnostics"),
        round,
        correct,
    );
}

// ---- Small helpers ----

/// Open every file in `paths` that isn't open, returning the URIs opened.
fn open_all(session: &mut Session<'_>, paths: &[PathBuf]) -> Vec<String> {
    let mut opened = Vec::new();
    for path in paths {
        let uri = file_uri(path);
        if session.client.version(&uri).is_none() && session.open(path).is_ok() {
            opened.push(uri);
        }
    }
    opened
}

fn close_all(session: &mut Session<'_>, uris: &[String]) {
    for uri in uris {
        let _ = session.client.close(uri);
    }
}

fn sleep_until(at: Instant) {
    let left = at.saturating_duration_since(Instant::now());
    if !left.is_zero() {
        std::thread::sleep(left);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::servers::session::registration;
    use crate::servers::session::tests::Fixture;

    /// REQ-3990: a server that registers its diagnostic provider after
    /// `initialized`, with `workspaceDiagnostics` in the registration's
    /// options, offers D5's request.
    #[test]
    fn workspace_diagnostics_are_offered_through_a_registration() {
        let registered = [registration(
            "textDocument/diagnostic",
            json!({"identifier": "vlie", "workspaceDiagnostics": true}),
        )];
        assert!(offers_workspace_diagnostics(&json!({}), &registered));
        let advertised = json!({"diagnosticProvider": {"workspaceDiagnostics": true}});
        assert!(offers_workspace_diagnostics(&advertised, &[]));
        let document_only = [registration(
            "textDocument/diagnostic",
            json!({"workspaceDiagnostics": false}),
        )];
        assert!(!offers_workspace_diagnostics(&json!({}), &document_only));
        assert!(!offers_workspace_diagnostics(&json!({}), &[]));
    }

    #[test]
    fn an_offset_and_a_position_convert_in_utf16_units() {
        let text = "ab\nx\u{1F600}y\nlast";
        let y = text.find('y').unwrap();
        assert_eq!(position_at(text, y), (1, 3));
        assert_eq!(offset_at(text, 1, 3), Some(y));
        assert_eq!(offset_at(text, 2, 0), Some(text.find("last").unwrap()));
        assert_eq!(offset_at(text, 0, 99), Some(2));
        assert_eq!(offset_at(text, 3, 0), None);
    }

    #[test]
    fn an_incremental_edit_sends_its_range_on_the_old_text() {
        let mut doc = test_doc("a\u{e9}b\ncd\n", false);
        let changes = doc.edit(3, 3, "X");
        assert_eq!(
            changes,
            json!([{"range": {"start": {"line": 0, "character": 2},
                "end": {"line": 0, "character": 2}}, "text": "X"}])
        );
        assert_eq!(doc.text, "a\u{e9}Xb\ncd\n");
    }

    #[test]
    fn a_full_edit_sends_the_whole_new_text() {
        let mut doc = test_doc("abc", true);
        assert_eq!(doc.edit(1, 2, ""), json!([{"text": "ac"}]));
    }

    #[test]
    fn replacing_the_whole_text_sends_only_what_differs() {
        let mut doc = test_doc("one\ntwo\nthree\n", false);
        let changes = doc.replace_all("one\nTWO!\nthree\n");
        assert_eq!(
            changes[0]["range"]["start"],
            json!({"line": 1, "character": 0})
        );
        assert_eq!(
            changes[0]["range"]["end"],
            json!({"line": 1, "character": 3})
        );
        assert_eq!(changes[0]["text"], "TWO!");
        assert_eq!(doc.text, "one\nTWO!\nthree\n");
    }

    #[test]
    fn an_edit_then_its_undo_returns_to_the_original() {
        let mut doc = test_doc("class A {\n}\n", false);
        doc.edit(10, 10, "  int x;\n");
        let undo = doc.replace_all("class A {\n}\n");
        assert_eq!(undo[0]["text"], "");
        assert_eq!(
            undo[0]["range"]["start"],
            json!({"line": 1, "character": 0})
        );
        assert_eq!(undo[0]["range"]["end"], json!({"line": 2, "character": 0}));
        assert_eq!(doc.text, doc.original);
    }

    #[test]
    fn the_differing_part_keeps_to_character_boundaries() {
        assert_eq!(differing("x\u{e9}y", "x\u{e8}y"), (1, 3, 3));
        assert_eq!(differing("aaa", "aa"), (2, 3, 2));
        assert_eq!(differing("same", "same"), (4, 4, 4));
    }

    #[test]
    fn the_sync_kind_reads_as_a_number_or_an_options_object() {
        assert_eq!(change_kind(&json!({"textDocumentSync": 1})), 1);
        assert_eq!(change_kind(&json!({"textDocumentSync": {"change": 2}})), 2);
        assert_eq!(
            change_kind(&json!({"textDocumentSync": {"openClose": true}})),
            0
        );
        assert_eq!(change_kind(&json!({})), 0);
        assert_eq!(sync_kinds(1), vec![true]);
        assert_eq!(sync_kinds(2), vec![false, true]);
        assert!(sync_kinds(0).is_empty());
    }

    #[test]
    fn the_save_options_read_whether_the_text_is_wanted() {
        let caps = |save: Value| json!({"textDocumentSync": {"change": 2, "save": save}});
        assert_eq!(save_options(&caps(json!(true))), Some(false));
        assert_eq!(
            save_options(&caps(json!({"includeText": true}))),
            Some(true)
        );
        assert_eq!(save_options(&caps(json!(false))), None);
        assert_eq!(save_options(&json!({"textDocumentSync": 2})), None);
    }

    #[test]
    fn a_parameter_goes_after_the_paren_with_a_comma_when_needed() {
        let text = "class A {\n  void f(int a) {}\n  void g( ) {}\n}\n";
        let f = parameter_insertion(text, vlie_bench_harness::facts::schema::Pos(1, 7)).unwrap();
        assert_eq!(&text[..f.0], "class A {\n  void f(");
        assert_eq!(f.1, "int vlieBenchAdded, ");
        let g = parameter_insertion(text, vlie_bench_harness::facts::schema::Pos(2, 7)).unwrap();
        assert_eq!(g.1, "int vlieBenchAdded");
    }

    #[test]
    fn the_paste_block_has_the_count_and_balanced_braces() {
        let a = "package p;\nclass A {\n  void f() {\n    x();\n  }\n}\n";
        let b = "class B {\n  int y;\n}\n";
        let block = paste_block(&[a, b], 10);
        assert_eq!(block.lines().count(), 10);
        assert_eq!(braces(&block), 0);
        assert!(block.starts_with("  void f() {\n    x();\n  }\n  int y;\n"));
        let cut = paste_block(&[a], 2);
        assert_eq!(cut, "  void f() {\n}\n");
    }

    fn class_a() -> (&'static str, &'static str, Vec<Value>) {
        let decl = json!({"k": "decl", "file": "A.java", "kind": "class", "name": "A",
            "owner": "p", "sym": "p.A", "name_range": [0, 6, 0, 7], "range": [0, 0, 2, 1],
            "access": "public", "static": false, "top": true});
        let scope = json!({"k": "scope", "file": "A.java", "pos": [1, 4], "locals": [],
            "fields": ["x"]});
        let supers = json!({"k": "super", "file": "A.java", "sym": "p.A", "name": "A",
            "kind": "class", "name_range": [0, 6, 0, 7], "supers": [], "body_end": [2, 0],
            "overridable": ["run"]});
        (
            "A.java",
            "class A {\n    int x;\n}\n",
            vec![decl, scope, supers],
        )
    }

    /// REQ-3944: a crash is a crash in every edit scenario, also when the
    /// scenario finds it as it opens a file or asks for a reference answer.
    #[test]
    fn every_edit_scenario_of_a_dead_server_records_a_crash() {
        let (name, text, facts) = class_a();
        let fixture = Fixture::new(&[(name, text)], &facts);
        let capabilities = json!({"textDocumentSync": {"change": 2, "save": true},
            "foldingRangeProvider": true, "documentSymbolProvider": true,
            "diagnosticProvider": {}});
        let mut session = fixture.dead_session(capabilities);
        let plan = Plan {
            rounds: 1,
            positions: 1,
            ..Plan::default()
        };
        run('C', &mut session, &plan);
        run('D', &mut session, &plan);
        for id in [
            "C1", "C5", "C6", "C7", "C8", "C9", "C10", "C11", "D1", "D3", "D4",
        ] {
            assert_eq!(session.outcomes(id), [Outcome::Crashed], "{id}");
        }
    }

    /// REQ-3944: C7's body records C8 as well, also when the server is gone
    /// before the file opens.
    #[test]
    fn a_paste_into_a_dead_server_is_a_crash_of_its_undo_too() {
        let (name, text, facts) = class_a();
        let fixture = Fixture::new(&[(name, text)], &facts);
        let mut session = fixture.dead_session(json!({"textDocumentSync": 2}));
        let plan = Plan {
            positions: 1,
            ..Plan::default()
        };
        paste_and_undo(&mut session, &plan, catalog::find("C7").unwrap(), 0);
        for id in ["C7", "C8"] {
            assert_eq!(session.outcomes(id), [Outcome::Crashed], "{id}");
        }
    }

    /// REQ-3944: a server that crashes on the planted error never gives the
    /// diagnostics of its fix, which isn't a project without a site.
    #[test]
    fn a_crash_on_the_planted_error_is_a_crash_of_its_fix_too() {
        let (name, text, facts) = class_a();
        let fixture = Fixture::new(&[(name, text)], &facts);
        let capabilities = json!({"textDocumentSync": 2, "diagnosticProvider": {}});
        let mut session = fixture.session(capabilities, |_| None);
        let plan = Plan {
            positions: 1,
            ..Plan::default()
        };
        body_edit(&mut session, &plan, catalog::find("D1").unwrap(), 0);
        for id in ["D1", "D4"] {
            assert_eq!(session.outcomes(id), [Outcome::Crashed], "{id}");
        }
    }

    /// REQ-3943: a file with a class in it has a fold and a symbol, so an
    /// empty list is a wrong answer that arrives faster than a right one.
    #[test]
    fn an_empty_syntax_answer_is_no_keystroke_time() {
        let (name, text, facts) = class_a();
        let fixture = Fixture::new(&[(name, text)], &facts);
        let capabilities = json!({"textDocumentSync": 2, "foldingRangeProvider": true});
        let mut session = fixture.session(capabilities, |_| Some(Ok(json!([]))));
        let plan = Plan {
            positions: 1,
            ..Plan::default()
        };
        burst(&mut session, &plan, catalog::find("C10").unwrap(), 0);
        assert_eq!(session.outcomes("C10"), [Outcome::Failed]);
    }

    /// The protocol applies edits at one position in their array order.
    #[test]
    fn inserts_at_one_position_keep_their_order() {
        let (name, text, facts) = class_a();
        let fixture = Fixture::new(&[(name, text)], &facts);
        let at = json!({"line": 0, "character": 0});
        let insert = |text: &str| json!({"range": {"start": at, "end": at}, "newText": text});
        let edits = json!([insert("a"), insert("b")]);
        let mut session = fixture.session(json!({}), move |_| Some(Ok(edits.clone())));
        let mut doc = Doc::open(&mut session, &fixture.dir.path().join(name), false).unwrap();
        will_save_edits(&mut session, catalog::find("C9").unwrap(), 0, &mut doc);
        assert_eq!(doc.text, format!("ab{text}"));
    }

    /// C9 writes its error to the clone every later scenario and session
    /// reads, so it takes it out again although the server crashed.
    #[test]
    fn a_save_leaves_the_file_as_it_was_when_the_server_crashes() {
        let text = "class A {\n    int x;\n}\n";
        let scope = json!({"k": "scope", "file": "A.java", "pos": [1, 4], "locals": [],
            "fields": ["x"]});
        let fixture = Fixture::new(&[("A.java", text)], &[scope]);
        let capabilities = json!({"textDocumentSync": {"change": 2, "save": true},
            "diagnosticProvider": {}});
        let mut session = fixture.session(capabilities, |_| None);
        let plan = Plan {
            positions: 1,
            ..Plan::default()
        };
        save(&mut session, &plan, catalog::find("C9").unwrap(), 0);
        assert_eq!(session.outcomes("C9"), [Outcome::Crashed]);
        let left = std::fs::read_to_string(fixture.dir.path().join("A.java")).unwrap();
        assert_eq!(left, text);
    }

    /// A pull that passes after the limit is late, however long one request
    /// may take.
    #[test]
    fn a_pull_answered_after_the_limit_is_a_timeout() {
        let fixture = Fixture::new(&[], &[]);
        let mut session = fixture.session(json!({"diagnosticProvider": {}}), |_| {
            std::thread::sleep(Duration::from_millis(400));
            Some(Ok(json!({"items": []})))
        });
        let watches = [Watch::new("file:///p/A.java".to_string(), None, |_| true)];
        let deadline = Instant::now() + Duration::from_millis(50);
        let waited = pull_until(&mut session, &watches, &mut [None], &mut None, deadline);
        assert_eq!(waited, Err(Outcome::Timeout));
        let pulled = pull(&mut session, "file:///p/A.java", Duration::from_millis(50));
        assert_eq!(pulled, Err(Outcome::Timeout));
    }

    #[test]
    fn a_new_buffer_uses_the_type_and_errs_on_its_lines() {
        let text = new_buffer_text("// c\npackage a.b;\nclass T {}\n", "N", "T");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "package a.b;");
        assert_eq!(lines[NEW_BUFFER_USE_LINE as usize], "    T vlieBenchUse;");
        assert!(lines[NEW_BUFFER_ERROR_LINE as usize].contains("\"text\""));
    }

    #[test]
    fn error_lines_read_pull_reports_and_pushes() {
        let error = |line: u64, severity: u64| {
            json!({"severity": severity, "range": {"start": {"line": line, "character": 0},
                "end": {"line": line, "character": 1}}})
        };
        let pulled = json!({"kind": "full", "items": [error(3, 1), error(4, 2)]});
        let pushed = json!({"uri": "file:///a", "diagnostics": [error(7, 1)]});
        assert_eq!(error_lines(&pulled), BTreeSet::from([3]));
        assert_eq!(error_lines(&pushed), BTreeSet::from([7]));
    }

    #[test]
    fn an_identifier_ends_at_its_first_other_character() {
        assert_eq!(identifier_at("x.size()", 2), "size");
        assert_eq!(identifier_at("x.$a_1;", 2), "$a_1");
    }

    fn test_doc(text: &str, full: bool) -> Doc {
        Doc {
            uri: "file:///A.java".to_string(),
            path: PathBuf::from("/A.java"),
            text: text.to_string(),
            original: text.to_string(),
            full,
        }
    }
}
