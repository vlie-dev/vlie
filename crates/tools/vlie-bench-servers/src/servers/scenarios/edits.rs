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
use super::completion::content_change;
use super::stress::files::package_line;
use vlie_bench_harness::facts::check;
use vlie_bench_harness::facts::positions::{Category, Expected, Site};
use vlie_bench_harness::facts::schema::Pos;
use vlie_bench_harness::java_source::{code, scan};
use vlie_bench_harness::judge::{failed, failure, judge, judge_from, satisfies};
use vlie_bench_harness::lsp_client::answers::apply_edits;
use vlie_bench_harness::lsp_client::{Message, Response, sync_kind};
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
pub fn run(group: char, session: &mut Session<'_>, plan: &Plan) {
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
    let full = sync_kind(&session.capabilities) == 1;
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
    for full in sync_kinds(sync_kind(&session.capabilities)) {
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
    let full = sync_kind(&session.capabilities) == 1;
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
    let full = sync_kind(&session.capabilities) == 1;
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
                close_all(session, &opened);
                continue;
            }
        };
        let Some(insert) = parameter_insertion(&doc.text, site.position) else {
            session.record(spec, spec.title, round, (Outcome::NoSite, None));
            close_all(session, &opened);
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

/// Where adding `ADDED_PARAMETER` to the method whose name starts at
/// `name` goes, and the text to insert: just after its `(`, with a comma
/// when it already has parameters.
pub fn parameter_insertion(
    text: &str,
    name: vlie_bench_harness::facts::schema::Pos,
) -> Option<(usize, String)> {
    let start = offset_at(text, name.line(), name.character())?;
    let mut rest = code(text)
        .into_iter()
        .filter(|c| c.at >= start && !c.byte.is_ascii_whitespace());
    let after = rest.find(|c| c.byte == b'(')?.at + 1;
    let empty = rest.next().is_some_and(|c| c.byte == b')');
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
    let full = sync_kind(&session.capabilities) == 1;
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
pub const NEW_BUFFER_USE_LINE: u32 = 2;

/// The line of a new buffer that holds its planted error.
pub const NEW_BUFFER_ERROR_LINE: u32 = 3;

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
pub fn new_buffer_text(existing: &str, name: &str, used: &str) -> String {
    let package = package_line(existing);
    let package = package.trim_end();
    format!(
        "{package}\nclass {name} {{\n    {used} vlieBenchUse;\n    int vlieBenchError = \"text\";\n}}\n"
    )
}

// ---- C7, C8: a 2,000-line paste and its undo ----

/// C7 and C8: paste `PASTE_LINES` lines copied from other project files
/// before a class body's closing brace, then undo the paste. The paste's
/// errors must equal a fresh open's of the pasted text, and the undo's must
/// equal a fresh open's of the original.
pub fn paste_and_undo(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec, round: usize) {
    let Some(undo) = catalog::find("C8") else {
        return;
    };
    let facts = session.facts;
    let full = sync_kind(&session.capabilities) == 1;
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
/// each source's lines after its first line that opens a brace at its end, up
/// to the brace that closes it, cut only where no comment or text block is
/// open and with the braces the cut leaves open closed, so the block pastes
/// into a class body with balanced braces. Blank lines pad the block when the
/// sources run out.
pub fn paste_block(sources: &[&str], count: usize) -> String {
    let mut out: Vec<String> = Vec::with_capacity(count);
    for source in sources {
        let body = source_lines(source)
            .into_iter()
            .skip_while(|l| !l.opens)
            .skip(1);
        let mut depth: i64 = 0;
        // The block's length and depth where it may last be cut.
        let mut cut = (out.len(), depth);
        for line in body {
            let after = depth + line.braces;
            if after < 0 || out.len() + 1 + after as usize > count {
                break;
            }
            depth = after;
            out.push(line.text.to_string());
            if line.ends_in_code {
                cut = (out.len(), depth);
            }
        }
        out.truncate(cut.0);
        out.extend((0..cut.1).map(|_| "}".to_string()));
        if out.len() >= count {
            break;
        }
    }
    out.resize(count, String::new());
    let mut block = out.join("\n");
    block.push('\n');
    block
}

/// A line of Java source, as a paste cuts it.
struct SourceLine<'a> {
    text: &'a str,
    /// The opening braces of its code less the closing ones.
    braces: i64,
    /// Whether its code ends with an opening brace.
    opens: bool,
    /// Whether no comment or text block goes on past it.
    ends_in_code: bool,
}

fn source_lines(source: &str) -> Vec<SourceLine<'_>> {
    let (code, closed) = scan(source);
    let mut code = code.into_iter().peekable();
    let mut start = 0;
    source
        .split_inclusive('\n')
        .map(|line| {
            let end = start + line.len();
            start = end;
            let mut braces = 0;
            let mut last = None;
            let mut newline = false;
            while let Some(c) = code.next_if(|c| c.at < end) {
                braces += match c.byte {
                    b'{' => 1,
                    b'}' => -1,
                    _ => 0,
                };
                newline |= c.byte == b'\n';
                if !c.byte.is_ascii_whitespace() {
                    last = Some(c.byte);
                }
            }
            let text = line.strip_suffix('\n').unwrap_or(line);
            SourceLine {
                text: text.strip_suffix('\r').unwrap_or(text),
                braces,
                opens: last == Some(b'{'),
                ends_in_code: newline || (!line.ends_with('\n') && closed),
            }
        })
        .collect()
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
pub fn save(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec, round: usize) {
    let Some(include_text) = save_options(&session.capabilities) else {
        session.record(spec, spec.title, round, (Outcome::NotOffered, None));
        return;
    };
    let will_save = will_save_wait_until(&session.capabilities);
    let full = sync_kind(&session.capabilities) == 1;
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
pub fn will_save_edits(
    session: &mut Session<'_>,
    spec: &'static Spec,
    round: usize,
    doc: &mut Doc,
) {
    let response = session.request(
        "textDocument/willSaveWaitUntil",
        json!({"textDocument": {"uri": doc.uri}, "reason": 1}),
    );
    let mut edited = None;
    let sample = judge(response, false, |answer| {
        if answer.is_null() {
            return true;
        }
        edited = answer
            .as_array()
            .and_then(|edits| apply_edits(&doc.text, edits));
        edited.is_some()
    });
    session.record(spec, "willSaveWaitUntil answer", round, sample);
    if let Some(edited) = edited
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

/// C10: send `BURST_EDITS` keystrokes within one second, then one syntax
/// request, timed from the first edit; the answer must equal a fresh open's.
pub fn burst(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec, round: usize) {
    let Some(method) = syntax_method(session) else {
        session.record(spec, spec.title, round, (Outcome::NotOffered, None));
        return;
    };
    let full = sync_kind(&session.capabilities) == 1;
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
pub fn body_edit(session: &mut Session<'_>, plan: &Plan, spec: &'static Spec, round: usize) {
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
    let full = sync_kind(&session.capabilities) == 1;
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
pub fn offers_workspace_diagnostics(capabilities: &Value, messages: &[Message]) -> bool {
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
pub struct Doc {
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
    /// Tracks an opened document and the text it began with.
    pub fn new(uri: String, path: PathBuf, text: String, full: bool) -> Self {
        Self {
            uri,
            path,
            original: text.clone(),
            text,
            full,
        }
    }

    /// Current text after the applied edits.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Original text before the scenario.
    pub fn original(&self) -> &str {
        &self.original
    }

    /// Open `path` unless it's open, reading the text the server holds from
    /// disk: every scenario restores what it edits.
    pub fn open(session: &mut Session<'_>, path: &Path, full: bool) -> Result<Doc> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let uri = session.open(path)?;
        Ok(Doc::new(uri, path.to_path_buf(), text, full))
    }

    /// Replace the bytes `start..end` with `insert`, returning the
    /// `contentChanges` that say so.
    pub fn edit(&mut self, start: usize, end: usize, insert: &str) -> Value {
        let (start_line, start_column) = position_at(&self.text, start);
        let (end_line, end_column) = position_at(&self.text, end);
        self.text.replace_range(start..end, insert);
        content_change(
            self.full,
            &self.text,
            (Pos(start_line, start_column), Pos(end_line, end_column)),
            insert,
        )
    }

    /// Change the whole text to `new`, as one range over what differs.
    pub fn replace_all(&mut self, new: &str) -> Value {
        let (start, old_end, new_end) = differing(&self.text, new);
        let insert = new[start..new_end].to_string();
        self.edit(start, old_end, &insert)
    }

    /// Put the original text back through `didChange`, returning when the
    /// change went out, or `None` when nothing had changed.
    pub fn restore(&mut self, session: &mut Session<'_>) -> Result<Option<Instant>> {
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
pub fn offset_at(text: &str, line: u32, character: u32) -> Option<usize> {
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
pub fn position_at(text: &str, offset: usize) -> (u32, u32) {
    let at = vlie_bench_harness::lsp_client::text::pos_of(text, offset);
    (at.line(), at.character())
}

/// Where `old` and `new` differ: the length of their common prefix, and
/// where the differing part ends in each, keeping a common suffix out. Every
/// bound is a character boundary in both.
pub fn differing(old: &str, new: &str) -> (usize, usize, usize) {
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
pub fn identifier_at(text: &str, at: usize) -> &str {
    let rest = &text[at..];
    let end = rest
        .char_indices()
        .find(|(_, c)| !(c.is_alphanumeric() || *c == '_' || *c == '$'))
        .map_or(rest.len(), |(i, _)| i);
    &rest[..end]
}

// ---- Capabilities ----

/// The sync kinds C6 types in, as whether each sends the whole text: a
/// full server takes only whole texts, and an incremental one takes ranges
/// and, as LSP's change event allows, whole texts too.
pub fn sync_kinds(kind: u64) -> Vec<bool> {
    match kind {
        1 => vec![true],
        2 => vec![false, true],
        _ => Vec::new(),
    }
}

/// Whether the server asks for `didSave`, and if so whether with the text.
pub fn save_options(capabilities: &Value) -> Option<bool> {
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
pub struct Watch {
    uri: String,
    /// The version just sent for an edited file; a push for an older one is
    /// stale (REQ-3946).
    version: Option<i32>,
    check: Box<dyn Fn(&Value) -> bool>,
}

impl Watch {
    /// A diagnostic check for a URI and optional expected document version.
    pub fn new(
        uri: String,
        version: Option<i32>,
        check: impl Fn(&Value) -> bool + 'static,
    ) -> Self {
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
pub fn pull_until(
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
pub fn pull(
    session: &mut Session<'_>,
    uri: &str,
    limit: Duration,
) -> Result<Option<Value>, Outcome> {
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

pub(crate) fn is_retry(error: &Value) -> bool {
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
pub fn error_lines(answer: &Value) -> BTreeSet<u32> {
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
