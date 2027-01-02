// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Group K: folding, selection and linked editing ranges, document links,
//! and semantic tokens in full, as a delta after an edit, and for a range.

use std::cell::RefCell;
use std::collections::BTreeSet;

use anyhow::Result;
use serde_json::{Value, json};

use crate::servers::Plan;
use crate::servers::catalog::Spec;
use crate::servers::session::Session;
use vlie_bench_harness::facts::check;
use vlie_bench_harness::facts::positions::{Category, Expected, Site};
use vlie_bench_harness::facts::schema::Pos;
use vlie_bench_harness::judge::{self, failed};
use vlie_bench_harness::outcome::Outcome;
use vlie_bench_harness::record::Unit;

use super::{Doc, document, judge_since, not_offered, offered, offers_option, per_document};
use vlie_bench_harness::lsp_client::answers::{
    Token, apply_token_delta, decode_tokens, lsp_position, lsp_range, read_range, token_data,
};

const FULL: &str = "textDocument/semanticTokens/full";
const DELTA: &str = "textDocument/semanticTokens/full/delta";
const RANGE: &str = "textDocument/semanticTokens/range";

/// The lines K7 asks tokens for.
const RANGE_LINES: u32 = 100;

pub(super) fn run(session: &mut Session<'_>, plan: &Plan) {
    let largest = session.facts.largest_file(u32::MAX).map(|s| s.file);
    folding(session, plan, largest.as_deref());
    selection(session, plan);
    linked_editing(session, plan);
    links(session, plan);
    full_tokens(session, plan, largest.as_deref());
    delta_tokens(session, plan, largest.as_deref());
    range_tokens(session, plan, largest.as_deref());
}

/// K1: folding ranges on the largest file, each after an edit; passes when
/// every multi-line type body, method body and block javac found has a range
/// starting on a line from its construct's first line to its `{`'s, with the
/// answer's range count recorded beside it, since imports and comments fold
/// too.
fn folding(session: &mut Session<'_>, plan: &Plan, file: Option<&std::path::Path>) {
    let (Some(spec), Some(file)) = (offered(session, "K1"), file) else {
        return;
    };
    let folds = session.facts.folds(file);
    let counts = RefCell::new(Vec::new());
    per_document(
        session,
        plan,
        (spec, spec.title),
        &[file],
        plan.positions,
        ("textDocument/foldingRange", |d: &Doc| document(&d.uri)),
        |a| {
            let found = check::folds_start(a, &folds);
            if found.passed {
                counts.borrow_mut().push(found.count);
            }
            found.passed
        },
    );
    record_counts(session, spec, "ranges in the list", counts.into_inner());
}

/// Record each passing answer's item count under `figure`.
fn record_counts(session: &mut Session<'_>, spec: &Spec, figure: &str, counts: Vec<usize>) {
    for count in counts {
        session.record_once_in(spec.id, figure, Unit::Count, count as f64);
    }
}

/// K2: the selection range at a local's use; passes when the innermost
/// range holds the position and has a parent.
fn selection(session: &mut Session<'_>, plan: &Plan) {
    let Some(spec) = offered(session, "K2") else {
        return;
    };
    let sites = session
        .facts
        .positions(Category::LocalIdentifier, plan.positions);
    super::per_site_with(
        session,
        plan,
        (spec, spec.title),
        &sites,
        (
            "textDocument/selectionRange",
            |uri: &str, site: &Site| json!({"textDocument": {"uri": uri}, "positions": [lsp_position(site.position)]}),
        ),
        |site, a| selection_holds(a, site.position),
    );
}

/// K3: linked editing ranges at a statement label and at the `break` and
/// `continue` naming it, where every server that answers is required to
/// (REQ-4010); passes when they cover the label and each of its uses.
fn linked_editing(session: &mut Session<'_>, plan: &Plan) {
    let Some(spec) = offered(session, "K3") else {
        return;
    };
    let sites = session
        .facts
        .positions(Category::StatementLabel, plan.positions);
    super::per_site(
        session,
        plan,
        spec,
        spec.title,
        &sites,
        "textDocument/linkedEditingRange",
        |site, a| linked_ranges_cover(a, site),
    );
}

/// K4: document links on a spread of the files whose comments hold URLs,
/// each after an edit; passes when the link count equals the URLs in the
/// file's comments and each URL is a link's target, with the count recorded.
/// A project with no such URL takes a spread of every file, each expecting no
/// link.
fn links(session: &mut Session<'_>, plan: &Plan) {
    let Some(spec) = offered(session, "K4") else {
        return;
    };
    let files = session.facts.link_files(plan.positions);
    let counts = RefCell::new(Vec::new());
    for expectation in &files {
        let text = match std::fs::read_to_string(&expectation.file) {
            Ok(text) => text,
            Err(e) => {
                session.record(spec, spec.title, 0, failed(&e.into()));
                continue;
            }
        };
        per_document(
            session,
            plan,
            (spec, spec.title),
            &[expectation.file.as_path()],
            1,
            ("textDocument/documentLink", |d: &Doc| document(&d.uri)),
            |a| {
                let found = check::links_match(a, &text, &expectation.expected);
                if found.passed {
                    counts.borrow_mut().push(found.count);
                }
                found.passed
            },
        );
    }
    record_counts(session, spec, "links in the list", counts.into_inner());
}

/// K2: whether the innermost range of a selection-range answer holds `at` and
/// has a parent.
pub fn selection_holds(answer: &Value, at: Pos) -> bool {
    let first = &answer[0];
    read_range(&first["range"]).is_some_and(|(s, e)| s <= at && at <= e)
        && first.get("parent").is_some_and(Value::is_object)
}

/// K3: whether the linked editing ranges cover each occurrence of the site's
/// label in its file.
pub fn linked_ranges_cover(answer: &Value, site: &Site) -> bool {
    let Expected::Target(target) = &site.expected else {
        return false;
    };
    let ranges: Vec<(Pos, Pos)> = answer["ranges"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(read_range)
        .collect();
    !ranges.is_empty()
        && target
            .occurrences
            .iter()
            .filter(|o| o.file == site.file)
            .all(|o| {
                ranges
                    .iter()
                    .any(|(s, e)| *s <= o.range.start() && o.range.start() < *e)
            })
}

/// K5: whether `answer` is semantic tokens: a non-empty `data` array of whole
/// tokens, five integers each.
pub fn are_tokens(answer: &Value) -> bool {
    token_data(answer).is_some_and(|d| !d.is_empty() && decode_tokens(&d).is_some())
}

/// K6: whether a delta answer turns the `previous` data into the `fresh`
/// full request's: by its edits, or by data of its own.
pub fn delta_matches(answer: &Value, previous: &[u64], fresh: Option<&[u64]>) -> bool {
    let next = match answer.get("edits").and_then(Value::as_array) {
        Some(edits) => apply_token_delta(previous, edits),
        None => token_data(answer),
    };
    next.is_some_and(|next| fresh == Some(next.as_slice()))
}

/// K7: the first lines of the windows asked for in a file of `lines` lines,
/// up to `count` of them spread from its start to its last whole window.
pub fn range_starts(lines: u32, count: usize) -> Vec<u32> {
    let starts: Vec<u32> = (0..lines.saturating_sub(RANGE_LINES).max(1)).collect();
    super::evenly(&starts, count)
}

/// K7: whether the answer holds every token the `full` request has in the
/// window of 100 lines from `start`.
pub fn window_is_complete(answer: &Value, full: Option<&[Token]>, start: u32) -> bool {
    let (Some(full), Some(found)) = (full, token_data(answer).and_then(|d| decode_tokens(&d)))
    else {
        return false;
    };
    let found: BTreeSet<Token> = found.into_iter().collect();
    let window = u64::from(start)..u64::from(start) + u64::from(RANGE_LINES);
    full.iter()
        .filter(|t| window.contains(&t.0))
        .all(|t| found.contains(t))
}

/// K5: full semantic tokens on the largest file, each after an edit.
fn full_tokens(session: &mut Session<'_>, plan: &Plan, file: Option<&std::path::Path>) {
    let (Some(spec), Some(file)) = (offered(session, "K5"), file) else {
        return;
    };
    if !offers_option(session, "semanticTokensProvider", "/full") {
        not_offered(session, spec, spec.title);
        return;
    }
    per_document(
        session,
        plan,
        (spec, spec.title),
        &[file],
        plan.positions,
        (FULL, |d: &Doc| document(&d.uri)),
        are_tokens,
    );
}

/// A full answer's data and the result id a delta starts from.
type Full = (Vec<u64>, Option<String>);

/// The data and result id of a full semantic-tokens request for `doc`, or
/// `None` when the server answers with anything else.
fn full_now(session: &mut Session<'_>, doc: &Doc) -> Result<Option<Full>> {
    let response = session.request(FULL, document(&doc.uri))?;
    Ok(response.result.ok().and_then(|answer| {
        let id = answer["resultId"].as_str().map(str::to_string);
        Some((token_data(&answer)?, id))
    }))
}

/// K6: an edit, then the delta from the previous result, timed from the
/// edit to the delta's last byte; passes when the previous data with the
/// delta applied equals a fresh full request's.
fn delta_tokens(session: &mut Session<'_>, plan: &Plan, file: Option<&std::path::Path>) {
    let (Some(spec), Some(file)) = (offered(session, "K6"), file) else {
        return;
    };
    if !offers_option(session, "semanticTokensProvider", "/full/delta") {
        not_offered(session, spec, spec.title);
        return;
    }
    let opened = Doc::open(session, file).and_then(|doc| Ok((full_now(session, &doc)?, doc)));
    let (mut previous, mut doc) = match opened {
        Ok(opened) => opened,
        Err(e) => {
            session.record(spec, spec.title, 0, failed(&e));
            return;
        }
    };
    for round in 0..plan.rounds {
        for _ in 0..plan.positions {
            let outcome = delta_once(session, &mut doc, &mut previous);
            session.record(spec, spec.title, round, outcome);
        }
    }
    doc.restore(session);
}

fn delta_once(
    session: &mut Session<'_>,
    doc: &mut Doc,
    previous: &mut Option<Full>,
) -> (Outcome, Option<f64>) {
    let Some((data, Some(id))) = previous.take() else {
        return match full_now(session, doc) {
            Ok(full) => {
                *previous = full;
                (Outcome::Failed, None)
            }
            Err(e) => failed(&e),
        };
    };
    let edited = match doc.bump(session) {
        Ok(edited) => edited,
        Err(e) => return failed(&e),
    };
    if session.repeats(DELTA, &doc.uri) {
        *previous = Some((data, Some(id)));
        return (Outcome::Cached, None);
    }
    let params = json!({"textDocument": {"uri": doc.uri}, "previousResultId": id});
    let response = session.request(DELTA, params);
    let fresh = match full_now(session, doc) {
        Ok(fresh) => fresh,
        Err(e) => return failed(&e),
    };
    let outcome = judge_since(edited, response, |a| {
        delta_matches(a, &data, fresh.as_ref().map(|(data, _)| data.as_slice()))
    });
    *previous = fresh;
    outcome
}

/// K7: semantic tokens for 100-line windows spread over the largest file;
/// passes when the answer holds every token a full request has in the
/// window.
fn range_tokens(session: &mut Session<'_>, plan: &Plan, file: Option<&std::path::Path>) {
    let (Some(spec), Some(file)) = (offered(session, "K7"), file) else {
        return;
    };
    if !offers_option(session, "semanticTokensProvider", "/range") {
        not_offered(session, spec, spec.title);
        return;
    }
    let opened = Doc::open(session, file).and_then(|doc| Ok((full_now(session, &doc)?, doc)));
    let (full, mut doc) = match opened {
        Ok(opened) => opened,
        Err(e) => {
            session.record(spec, spec.title, 0, failed(&e));
            return;
        }
    };
    let full = full.and_then(|(data, _)| decode_tokens(&data));
    let lines = doc.text.lines().count() as u32;
    let starts = range_starts(lines, plan.positions);
    for round in 0..plan.rounds {
        for &start in &starts {
            let outcome = range_once(session, spec, &doc, full.as_deref(), start);
            session.record(spec, spec.title, round, outcome);
        }
    }
    doc.restore(session);
}

fn range_once(
    session: &mut Session<'_>,
    spec: &Spec,
    doc: &Doc,
    full: Option<&[Token]>,
    start: u32,
) -> (Outcome, Option<f64>) {
    let end = start + RANGE_LINES;
    let range = lsp_range(Pos(start, 0), Pos(end, 0));
    let params = json!({"textDocument": {"uri": doc.uri}, "range": range});
    let response = session.request(RANGE, params);
    judge::judge(response, super::to_last_byte(spec), |a| {
        window_is_complete(a, full, start)
    })
}
