// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Group M: cancellation, requests before indexed, and requests kept in
//! flight with edits between them (REQ-3961, REQ-3962, REQ-3963).

use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{Doc, InFlight, ONCE, at_position, diagnostics_after, offered, position_of};
use crate::servers::Plan;
use crate::servers::catalog::{self, Spec};
use crate::servers::record::ScenarioResult;
use crate::servers::session::{REQUEST_TIMEOUT, Session, seconds};
use vlie_bench_harness::facts::documents::Fold;
use vlie_bench_harness::facts::positions::{Category, Expected, Site};
use vlie_bench_harness::facts::schema::Pos;
use vlie_bench_harness::facts::{Facts, check};
use vlie_bench_harness::judge::{self, failed, failure, satisfies};
use vlie_bench_harness::lsp_client::Response;
use vlie_bench_harness::outcome::Outcome;
use vlie_bench_harness::servers::{Description, LaunchContext};

/// How long a request runs before M1 cancels it.
const CANCEL_AFTER: Duration = Duration::from_millis(5);

/// How many completions M2 keeps in flight.
const IN_FLIGHT: usize = 5;

/// How long after `initialized` M3 sends its requests.
const BEFORE_INDEXED: Duration = Duration::from_millis(500);

/// How long M3 waits for a request a server hasn't advertised to be
/// registered, before it counts the request as not offered.
const REGISTRATION_WAIT: Duration = Duration::from_secs(5);

/// How long after the newest completion's answer M2 waits for an older one.
/// A server may drop an older completion without answering it, and waiting
/// out the 60 s a request may take for each would idle most of a run; the
/// older ones share this wait, and one that comes later is not counted as
/// stale.
const OLDER_GRACE: Duration = Duration::from_secs(2);

/// M4's pace and length: a request every 10 ms for 30 s.
const STORM_GAP: Duration = Duration::from_millis(10);
const STORM_LENGTH: Duration = Duration::from_secs(30);

/// The statement M5 inserts at a statement start: a type error on its line.
const BROKEN_STATEMENT: &str = "int vlieBenchEdit = \"text\"; ";

pub(super) fn run(session: &mut Session<'_>, plan: &Plan) {
    cancellation(session, plan);
    newest_wins(session, plan);
    storm(session, plan);
    edit_during_references(session, plan);
}

/// M1: a workspace symbol query for everything, cancelled after
/// [`CANCEL_AFTER`], timed from the cancel to the response.
fn cancellation(session: &mut Session<'_>, plan: &Plan) {
    let Some(spec) = offered(session, "M1") else {
        return;
    };
    for round in 0..plan.rounds {
        let (figure, sample) = cancel_once(session);
        session.record(spec, figure, round, sample);
    }
}

/// One cancelled request's figure and sample. A response of either kind
/// after the cancel passes.
fn cancel_once(session: &mut Session<'_>) -> (&'static str, Sample) {
    const FIGURE: &str = "cancel to response";
    let sent = session
        .client
        .send_request("workspace/symbol", json!({"query": ""}));
    let id = match sent {
        Ok(id) => id,
        Err(e) => return (FIGURE, failed(&e)),
    };
    std::thread::sleep(CANCEL_AFTER);
    let cancelled = match session.client.cancel(id) {
        Ok(at) => at,
        Err(e) => return (FIGURE, failed(&e)),
    };
    match session.client.wait_response(id, REQUEST_TIMEOUT) {
        Ok(r) if r.first < cancelled => ("answered before the cancel", uncancelled(&r)),
        Ok(r) => (FIGURE, (Outcome::Passed, Some(seconds(r.first, cancelled)))),
        Err(e) => (FIGURE, failed(&e)),
    }
}

/// The sample of a response that arrived before its request was cancelled,
/// which measured no cancellation: a result is timed as any other, and an
/// error isn't a cancelled request's.
fn uncancelled(response: &Response) -> Sample {
    match response.result {
        Ok(_) => (Outcome::Passed, Some(response.latency().as_secs_f64())),
        Err(_) => (Outcome::Error, None),
    }
}

/// The member-select sites M2 types at: an expected member of four
/// characters or more, so five completions each see a longer prefix.
fn typing_sites(session: &Session<'_>, count: usize) -> Vec<(Site, String)> {
    session
        .facts
        .positions(Category::MemberSelect, count * 4)
        .into_iter()
        .filter_map(|site| match &site.expected {
            Expected::Label(label) if label.chars().count() >= IN_FLIGHT - 1 => {
                let label = label.clone();
                Some((site, label))
            }
            _ => None,
        })
        .take(count)
        .collect()
}

/// M2: at each site, the member's name is cleared and typed again one
/// character at a time, with a completion after each edit and none waited
/// for until the last is sent; each new completion cancels the one before,
/// as an editor does. The newest answer must name the member; an older
/// answer is `stale` when its items belong to a text older than the one it
/// was sent for, whenever it arrives (REQ-3946).
fn newest_wins(session: &mut Session<'_>, plan: &Plan) {
    let Some(spec) = offered(session, "M2") else {
        return;
    };
    let sites = typing_sites(session, plan.positions);
    for round in 0..plan.rounds {
        for (site, label) in &sites {
            five_in_flight(session, spec, site, label, round);
        }
    }
}

/// The end of the identifier that starts at `at` in `text`.
fn identifier_end(text: &str, at: Pos) -> Pos {
    let start = super::offset(text, at);
    let length: usize = text[start..]
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
        .map(char::len_utf8)
        .sum();
    position_of(text, start + length)
}

fn five_in_flight(session: &mut Session<'_>, spec: &Spec, site: &Site, label: &str, round: usize) {
    const FIGURE: &str = "newest of five completions";
    let mut doc = match Doc::open(session, &site.file) {
        Ok(doc) => doc,
        Err(e) => return session.record(spec, FIGURE, round, failed(&e)),
    };
    let ids = match type_with_completions(session, &mut doc, site.position, label) {
        Ok(ids) => ids,
        Err(e) => return session.record(spec, FIGURE, round, failed(&e)),
    };
    let Some((&newest, older)) = ids.split_last() else {
        return;
    };
    let answer = session.client.wait_response(newest, REQUEST_TIMEOUT);
    let newest_answer = answer.as_ref().ok().and_then(|r| r.result.clone().ok());
    let newest_typed = typed(label, older.len());
    let sample = judge::judge(answer, false, |a| check::completion_has(a, label));
    session.record(spec, FIGURE, round, sample);
    let deadline = Instant::now() + OLDER_GRACE;
    for (i, &id) in older.iter().enumerate() {
        let left = deadline.saturating_duration_since(Instant::now());
        let Ok(r) = session.client.wait_response(id, left) else {
            continue;
        };
        let stale = r
            .result
            .as_ref()
            .ok()
            .zip(newest_answer.as_ref())
            .is_some_and(|(a, n)| answered_older_text(a, &typed(label, i), n, &newest_typed));
        if stale {
            session.record(spec, FIGURE, round, (Outcome::Stale, None));
        }
    }
    let _ = doc.restore(session);
}

/// What M2 has typed of `label` when it sends completion `i`, counting from
/// 0: the member is cleared before the first and one character typed
/// before each after it.
fn typed(label: &str, i: usize) -> String {
    label.chars().take(i).collect()
}

/// Whether a completion `answer` to a request sent when `sent` was typed
/// holds items of an older text than that (REQ-3946): the server filters
/// by what was typed, as its `newest` answer, to the request sent when
/// `newest_typed` was, shows, and `answer` holds an item that what was
/// typed at the send rules out. A server that doesn't filter gives no sign
/// of the text it answered from, so none of its answers counts.
fn answered_older_text(answer: &Value, sent: &str, newest: &Value, newest_typed: &str) -> bool {
    let newest = item_words(newest);
    let filters = !newest_typed.is_empty()
        && !newest.is_empty()
        && newest.iter().all(|w| typed_into(newest_typed, w));
    filters && item_words(answer).iter().any(|w| !typed_into(sent, w))
}

/// The word each item of a completion answer is matched by: its filter text,
/// else its label.
fn item_words(answer: &Value) -> Vec<&str> {
    answer
        .as_array()
        .or_else(|| answer["items"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|item| {
            item["filterText"]
                .as_str()
                .or_else(|| item["label"].as_str())
        })
        .collect()
}

/// Whether `word` matches what was `typed` as a server filtering a list
/// does at its loosest: the typed characters appear in it in order, letter
/// case ignored.
fn typed_into(typed: &str, word: &str) -> bool {
    let mut letters = word.chars().flat_map(char::to_lowercase);
    typed
        .chars()
        .flat_map(char::to_lowercase)
        .all(|c| letters.any(|w| w == c))
}

/// Clear the member at `at` and type `label` back one character per edit,
/// sending a completion after each and `$/cancelRequest` for the one it
/// supersedes once the edit is sent, and return the completions' ids.
fn type_with_completions(
    session: &mut Session<'_>,
    doc: &mut Doc,
    at: Pos,
    label: &str,
) -> anyhow::Result<Vec<i64>> {
    let end = identifier_end(&doc.text, at);
    doc.edit(session, at, end, "")?;
    let mut column = at.1;
    let mut ids = Vec::new();
    let mut typed = label.chars();
    for i in 0..IN_FLIGHT {
        if i > 0
            && let Some(c) = typed.next()
        {
            let here = Pos(at.0, column);
            doc.edit(session, here, here, c.encode_utf8(&mut [0; 4]))?;
            column += c.len_utf16() as u32;
        }
        if let Some(&superseded) = ids.last() {
            session.client.cancel(superseded)?;
        }
        let params = at_position(&doc.uri, Pos(at.0, column));
        ids.push(
            session
                .client
                .send_request("textDocument/completion", params)?,
        );
    }
    Ok(ids)
}

/// M3: a session of its own, started after the main one has finished on the
/// same clone and the state it left, sends document symbols and a
/// completion [`BEFORE_INDEXED`] after `initialized`, waiting for no
/// milestone, and judges both like any other sample (REQ-3962). It runs
/// after the main session, never beside it, so the two processes share no
/// file the server writes. Returns M3's results, or the outcome that kept
/// the session from starting, which is `no site` for a project with no
/// member select to complete at.
pub(crate) fn before_indexed(
    desc: &Description,
    ctx: &LaunchContext,
    facts: &Facts,
    log: &Path,
) -> Result<Vec<ScenarioResult>, Outcome> {
    let Some(spec) = catalog::find("M3") else {
        return Ok(Vec::new());
    };
    let state = if desc.state.persists {
        "warm state"
    } else {
        "cold state"
    };
    let symbols_figure = format!("document symbols before indexed ({state})");
    let completion_figure = format!("completion before indexed ({state})");
    let Some((member, file)) = early_sites(facts) else {
        return Err(Outcome::NoSite);
    };
    let mut early = Session::start(desc, ctx, facts, &log.with_extension("m3.log"), "warm")
        .map_err(|e| failure(&e))?;
    let wake = early.initialized + BEFORE_INDEXED;
    std::thread::sleep(wake.saturating_duration_since(Instant::now()));
    let (symbols, completion) = early_requests(&mut early, &member, &file);
    early.record(spec, &symbols_figure, ONCE, symbols);
    early.record(spec, &completion_figure, ONCE, completion);
    Ok(early
        .finish()
        .into_iter()
        .filter(|r| r.id == "M3")
        .collect())
}

/// A member-select site and the symbols of its file.
fn early_sites(facts: &Facts) -> Option<(Site, Site)> {
    let member = facts
        .positions(Category::MemberSelect, 1)
        .into_iter()
        .next()?;
    let file = facts
        .positions(Category::SourceFile, usize::MAX)
        .into_iter()
        .find(|s| s.file == member.file)?;
    Some((member, file))
}

type Sample = (Outcome, Option<f64>);

fn early_requests(early: &mut Session<'_>, member: &Site, file: &Site) -> (Sample, Sample) {
    let offers_symbols = early.offers_within("documentSymbolProvider", REGISTRATION_WAIT);
    let offers_completion = early.offers_within("completionProvider", REGISTRATION_WAIT);
    let uri = match early.open(&file.file) {
        Ok(uri) => uri,
        Err(e) => return (failed(&e), failed(&e)),
    };
    let mut send = |offers: Result<bool, Outcome>, method, params| -> Result<i64, Outcome> {
        if !offers? {
            return Err(Outcome::NotOffered);
        }
        let sent = early.client.send_request(method, params);
        sent.map_err(|e| failure(&e))
    };
    let symbols = send(
        offers_symbols,
        "textDocument/documentSymbol",
        json!({"textDocument": {"uri": uri}}),
    );
    let completion = send(
        offers_completion,
        "textDocument/completion",
        at_position(&uri, member.position),
    );
    let mut wait = |sent: Result<i64, Outcome>, method: &str, expected: &Expected| match sent {
        Err(outcome) => (outcome, None),
        Ok(id) => {
            let answer = early.client.wait_response(id, REQUEST_TIMEOUT);
            judge::judge(answer, false, |a| satisfies(method, expected, a))
        }
    };
    (
        wait(symbols, "textDocument/documentSymbol", &file.expected),
        wait(completion, "textDocument/completion", &member.expected),
    )
}

/// One request of M4's storm: its method, params and the check its answer
/// passes.
struct Call {
    method: &'static str,
    params: Value,
    check: StormCheck,
}

/// What an answer of M4's storm has to hold.
enum StormCheck {
    /// The folds of the file's blocks.
    Folds(Vec<Fold>),
    /// The expected answer of the site the request asks at.
    Site(Expected),
}

impl Call {
    fn passes(&self, answer: &Value) -> bool {
        match &self.check {
            StormCheck::Folds(folds) => check::folds_start(answer, folds).passed,
            StormCheck::Site(expected) => satisfies(self.method, expected, answer),
        }
    }
}

/// The request classes of M4, the capability each needs and the category
/// its sites come from.
const STORM: &[(&str, &str, Category)] = &[
    (
        "textDocument/completion",
        "completionProvider",
        Category::MemberSelect,
    ),
    ("textDocument/hover", "hoverProvider", Category::CallSite),
    (
        "textDocument/definition",
        "definitionProvider",
        Category::CallSite,
    ),
    (
        "textDocument/documentHighlight",
        "documentHighlightProvider",
        Category::LocalIdentifier,
    ),
    (
        "textDocument/foldingRange",
        "foldingRangeProvider",
        Category::SourceFile,
    ),
];

/// The storm's requests, interleaved by class, for each class the server
/// offers; a class it doesn't offer is recorded `not offered`.
fn storm_calls(session: &mut Session<'_>, spec: &Spec, count: usize) -> Vec<Call> {
    let mut classes = Vec::new();
    for &(method, capability, category) in STORM {
        if !session.offers(capability) {
            session.record(spec, method, ONCE, (Outcome::NotOffered, None));
            continue;
        }
        let mut calls = Vec::new();
        for site in session.facts.positions(category, count) {
            let uri = match session.open(&site.file) {
                Ok(uri) => uri,
                Err(e) => {
                    session.record(spec, method, ONCE, failed(&e));
                    continue;
                }
            };
            let (params, check) = if category == Category::SourceFile {
                (
                    json!({"textDocument": {"uri": uri}}),
                    StormCheck::Folds(session.facts.folds(&site.file)),
                )
            } else {
                (
                    at_position(&uri, site.position),
                    StormCheck::Site(site.expected),
                )
            };
            calls.push(Call {
                method,
                params,
                check,
            });
        }
        classes.push(calls);
    }
    interleave(classes)
}

/// The first item of each list, then the second of each, and so on.
fn interleave<T>(lists: Vec<Vec<T>>) -> Vec<T> {
    let mut lists: Vec<_> = lists.into_iter().map(Vec::into_iter).collect();
    let mut out = Vec::new();
    loop {
        let before = out.len();
        out.extend(lists.iter_mut().filter_map(Iterator::next));
        if out.len() == before {
            return out;
        }
    }
}

/// M4: a request every [`STORM_GAP`] for [`STORM_LENGTH`], cycling through
/// the calls without waiting for any answer, each judged against its site
/// and recorded under its method.
fn storm(session: &mut Session<'_>, plan: &Plan) {
    let Some(spec) = offered(session, "M4") else {
        return;
    };
    let calls = storm_calls(session, spec, plan.positions);
    if calls.is_empty() {
        return;
    }
    let mut flight = InFlight::new(REQUEST_TIMEOUT);
    let started = Instant::now();
    let mut sent = 0;
    while started.elapsed() < STORM_LENGTH {
        let slot = started + STORM_GAP * sent as u32;
        std::thread::sleep(slot.saturating_duration_since(Instant::now()));
        let call = &calls[sent % calls.len()];
        let at = sent % calls.len();
        if let Err(e) = flight.send(&mut session.client, call.method, call.params.clone(), at) {
            session.record(spec, call.method, ONCE, failed(&e));
            break;
        }
        sent += 1;
        for (at, answer) in flight.harvest(&mut session.client) {
            record_storm(session, spec, &calls[at], answer);
        }
    }
    for (at, answer) in flight.drain(&mut session.client) {
        record_storm(session, spec, &calls[at], answer);
    }
}

fn record_storm(
    session: &mut Session<'_>,
    spec: &Spec,
    call: &Call,
    answer: anyhow::Result<Response>,
) {
    let sample = judge::judge(answer, false, |a| call.passes(a));
    session.record(spec, call.method, ONCE, sample);
}

/// M5: references on a common public name sent and left running, then a
/// statement with a type error inserted at a statement start, timed from
/// that edit to the first diagnostics of the edited file reporting it.
fn edit_during_references(session: &mut Session<'_>, plan: &Plan) {
    let Some(spec) = offered(session, "M5") else {
        return;
    };
    let names = session
        .facts
        .positions(Category::PublicMember, plan.positions);
    let edits = session
        .facts
        .positions(Category::UnqualifiedName, plan.positions);
    for round in 0..plan.rounds {
        for (name, edit) in names.iter().zip(&edits) {
            let sample = edit_while_references_run(session, name, edit);
            session.record(spec, "edit to correct diagnostics", round, sample);
        }
    }
}

fn edit_while_references_run(session: &mut Session<'_>, name: &Site, edit: &Site) -> Sample {
    let uri = match session.open(&name.file) {
        Ok(uri) => uri,
        Err(e) => return failed(&e),
    };
    let mut doc = match Doc::open(session, &edit.file) {
        Ok(doc) => doc,
        Err(e) => return failed(&e),
    };
    let mut params = at_position(&uri, name.position);
    params["context"] = json!({"includeDeclaration": true});
    let references = session
        .client
        .send_request("textDocument/references", params);
    let edited = match doc.edit(session, edit.position, edit.position, BROKEN_STATEMENT) {
        Ok(at) => at,
        Err(e) => return failed(&e),
    };
    let line = edit.position.0;
    let reported = diagnostics_after(session, &doc.uri, edited, REQUEST_TIMEOUT, |a| {
        check::error_on_line(a, line)
    });
    if let Ok(id) = references {
        let _ = session.client.wait_response(id, REQUEST_TIMEOUT);
    }
    let _ = doc.restore(session);
    match reported {
        Ok((at, _)) => (Outcome::Passed, Some(seconds(at, edited))),
        Err(outcome) => (outcome, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::servers::session::tests::Fixture;

    #[test]
    fn an_identifier_ends_at_its_last_identifier_character() {
        let text = "a.\n  list.size();";
        assert_eq!(identifier_end(text, Pos(1, 7)), Pos(1, 11));
        assert_eq!(identifier_end(text, Pos(1, 11)), Pos(1, 11));
    }

    /// REQ-3946: an older completion is `stale` only when its items belong
    /// to a text older than the one current when it was sent, never for
    /// arriving after the newest.
    #[test]
    fn a_completion_is_stale_only_when_its_items_predate_its_request() {
        let list = |labels: &[&str]| {
            let items: Vec<Value> = labels.iter().map(|l| json!({"label": l})).collect();
            json!({"isIncomplete": false, "items": items})
        };
        let newest = list(&["getName", "getNumber"]);
        // Sent after `ge` was typed, answered from the text with only `g`.
        assert!(answered_older_text(
            &list(&["getName", "gzip"]),
            "ge",
            &newest,
            "getN"
        ));
        // Answered from the text it was sent for, or a newer one.
        assert!(!answered_older_text(
            &list(&["getName", "getAge"]),
            "ge",
            &newest,
            "getN"
        ));
        assert!(!answered_older_text(&newest, "ge", &newest, "getN"));
        // A server that lists every member whatever was typed shows nothing.
        let unfiltered = list(&["equals", "getName", "hashCode"]);
        assert!(!answered_older_text(&unfiltered, "ge", &unfiltered, "getN"));
    }

    /// A cancelled request may be answered with an error; one that failed on
    /// its own before the cancel has no time.
    #[test]
    fn an_error_before_the_cancel_is_an_error() {
        let now = Instant::now();
        let response = |result| Response {
            result,
            sent: now,
            first: now + Duration::from_millis(3),
            last: now + Duration::from_millis(3),
        };
        assert_eq!(
            uncancelled(&response(Err(json!({"code": -32603})))).0,
            Outcome::Error
        );
        let (outcome, took) = uncancelled(&response(Ok(json!([]))));
        assert_eq!((outcome, took), (Outcome::Passed, Some(0.003)));
    }

    /// REQ-3943: a fold that no construct of the file starts isn't an answer
    /// to time, and the folds of its bodies are.
    #[test]
    fn the_storm_judges_folding_ranges_by_the_files_folds() {
        let block = json!({"k": "block", "file": "A.java", "kind": "type",
            "range": [0, 8, 3, 1], "head": [0, 0]});
        let text = "class A {\n\n\n}\n";
        let outcomes = |start: u32| {
            let fixture = Fixture::new(&[("A.java", text)], std::slice::from_ref(&block));
            let offered = json!({"foldingRangeProvider": true});
            let answer = json!([{"startLine": start, "endLine": 2}]);
            let mut session = fixture.session(offered, move |_| Some(Ok(answer.clone())));
            let spec = catalog::find("M4").unwrap();
            let calls = storm_calls(&mut session, spec, 1);
            let call = calls.first().unwrap();
            let answer = session.request(call.method, call.params.clone());
            record_storm(&mut session, spec, call, answer);
            session.outcomes("M4")
        };
        assert!(outcomes(0).contains(&Outcome::Passed));
        assert!(!outcomes(1).contains(&Outcome::Passed));
    }

    /// The older completions a server dropped share one wait after the
    /// newest, so four of them don't take four.
    #[test]
    fn the_older_completions_share_one_wait() {
        let text = "class A {\n    int n = b.getName();\n}\n";
        let fixture = Fixture::new(&[("A.java", text)], &[]);
        let mut session =
            fixture.unanswered(|n| (n == IN_FLIGHT).then(|| json!([{"label": "getName"}])));
        let site = Site {
            file: fixture.dir.path().join("A.java"),
            position: Pos(1, 14),
            expected: Expected::Label("getName".to_string()),
        };
        let started = Instant::now();
        let spec = catalog::find("M2").unwrap();
        five_in_flight(&mut session, spec, &site, "getName", 1);
        assert_eq!(session.outcomes("M2"), [Outcome::Passed]);
        assert!(
            started.elapsed() < OLDER_GRACE * 2,
            "{:?}",
            started.elapsed()
        );
    }

    /// REQ-4012: M3 runs in a session of its own, where nothing else gives
    /// it a row when the project has no member select to complete at.
    #[test]
    fn a_project_without_an_early_site_gives_m3_no_site() {
        let fixture = Fixture::new(&[], &[]);
        let ctx = LaunchContext {
            install: fixture.dir.path().to_path_buf(),
            jdk: None,
            heap: String::new(),
            collector: String::new(),
            state: fixture.dir.path().to_path_buf(),
            project: fixture.dir.path().to_path_buf(),
            port: None,
        };
        let log = fixture.dir.path().join("run0-cold.log");
        let started = before_indexed(&fixture.desc, &ctx, &fixture.facts, &log);
        assert_eq!(started.err(), Some(Outcome::NoSite));
    }

    /// REQ-3944: a server that exits before it registers a request didn't
    /// decline to offer it.
    #[test]
    fn a_crash_before_a_registration_is_a_crash_of_the_early_requests() {
        let fixture = Fixture::new(&[("A.java", "class A {}\n")], &[]);
        let site = |expected| Site {
            file: fixture.dir.path().join("A.java"),
            position: Pos(0, 0),
            expected,
        };
        let member = site(Expected::Label("x".to_string()));
        let file = site(Expected::Symbols(vec!["A".to_string()]));
        let started = Instant::now();
        let mut dead = fixture.dead_session(json!({}));
        let crashed = (Outcome::Crashed, None);
        assert_eq!(
            early_requests(&mut dead, &member, &file),
            (crashed, crashed)
        );
        let mut broken = fixture.broken_session();
        let error = (Outcome::Error, None);
        assert_eq!(early_requests(&mut broken, &member, &file), (error, error));
        // Nothing registers any more, so there is nothing to wait for.
        assert!(
            started.elapsed() < REGISTRATION_WAIT,
            "{:?}",
            started.elapsed()
        );
    }

    #[test]
    fn interleaving_takes_one_of_each_list_in_turn() {
        assert_eq!(
            interleave(vec![vec![1, 2, 3], vec![10], vec![20, 21]]),
            vec![1, 10, 20, 2, 21, 3]
        );
    }
}
