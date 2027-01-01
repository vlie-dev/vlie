// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Groups G to L: navigation, symbols, refactoring, formatting, syntax-class
//! requests, inlay hints and code lenses (ADR-0488 step 5).
//!
//! Each scenario looks its entry up in the catalog, records `not offered`
//! once and sends nothing when the server lacks the capability (REQ-3945),
//! and runs `plan.rounds` rounds of `plan.positions` sites, round 0 reported
//! apart (REQ-3978). A whole-document request is preceded by an edit, so a
//! sample measures a computation, and one sent again with no edit since is
//! recorded `cached` (REQ-3952).

mod formatting;
mod hints;
mod navigation;
mod refactoring;
mod symbols;
mod syntax;
pub(super) mod text;

use std::path::Path;
use std::time::Instant;

use anyhow::{Context as _, Result};
use serde_json::{Value, json};

use self::text::lsp_position;
use super::super::Plan;
use super::super::catalog::{self, Spec};
use super::super::session::{Session, seconds};
use vlie_bench_harness::facts::positions::Site;
use vlie_bench_harness::judge::{self, failed};
use vlie_bench_harness::lsp_client::Response;
use vlie_bench_harness::outcome::Outcome;

/// Run group `group`'s scenarios.
pub(super) fn run(group: char, session: &mut Session<'_>, plan: &Plan) {
    match group {
        'G' => navigation::run(session, plan),
        'H' => symbols::run(session, plan),
        'I' => refactoring::run(session, plan),
        'J' => formatting::run(session, plan),
        'K' => syntax::run(session, plan),
        'L' => hints::run(session, plan),
        _ => {}
    }
}

/// The catalog entry `id`, when the server offers its capability; otherwise
/// `not offered` is recorded once under the entry's title and `None`
/// returned.
fn offered(session: &mut Session<'_>, id: &str) -> Option<&'static Spec> {
    let spec = catalog::find(id)?;
    match spec.capability {
        Some(capability) if !session.offers(capability) => {
            session.record(spec, spec.title, 0, (Outcome::NotOffered, None));
            None
        }
        _ => Some(spec),
    }
}

/// Whether the server's `capability` options set `option`, as `true` or as
/// an options object, in `initialize` or in a registration (REQ-3990).
fn offers_option(session: &mut Session<'_>, capability: &str, option: &str) -> bool {
    matches!(
        session.provider_options(capability).pointer(option),
        Some(Value::Bool(true) | Value::Object(_))
    )
}

/// Record `figure` of `spec` as `not offered` once.
fn not_offered(session: &mut Session<'_>, spec: &Spec, figure: &str) {
    session.record(spec, figure, 0, (Outcome::NotOffered, None));
}

/// Record that `spec` was given nothing to resolve: `not offered`, under a
/// figure that says `why`, or what became of the server when it is gone,
/// because a server that crashed gave nothing for that reason (REQ-3944).
fn nothing_to_resolve(session: &mut Session<'_>, spec: &Spec, why: &str) {
    match session.gone() {
        Some(outcome) => session.record(spec, spec.title, 0, (outcome, None)),
        None => not_offered(session, spec, &format!("{}, {why}", spec.title)),
    }
}

/// Whether `spec` is timed to the response's last byte, as a list result is.
fn to_last_byte(spec: &Spec) -> bool {
    spec.stop == "response last byte"
}

/// The `TextDocumentPositionParams` of `site` in `uri`.
fn at(uri: &str, site: &Site) -> Value {
    json!({"textDocument": {"uri": uri}, "position": lsp_position(site.position)})
}

/// The params naming only the document `uri`.
fn document(uri: &str) -> Value {
    json!({"textDocument": {"uri": uri}})
}

/// The outcome of `response` under `check`, timed from `since` to the
/// response's last byte, for a figure whose clock starts before the request
/// it judges: an edit or an earlier request of the same chain.
fn judge_since(
    since: Instant,
    response: Result<Response>,
    check: impl FnOnce(&Value) -> bool,
) -> (Outcome, Option<f64>) {
    let last = response.as_ref().ok().map(|r| r.last);
    let (outcome, took) = judge::judge(response, true, check);
    (outcome, took.and(last).map(|l| seconds(l, since)))
}

/// The outcome of a site whose expected answer isn't of the kind the scenario
/// asks for, so there is nothing to send.
fn unsent() -> (Outcome, Option<f64>) {
    (Outcome::Error, None)
}

/// Send `method` at every site of every round and record each answer under
/// `figure`, judged by `check`.
fn per_site(
    session: &mut Session<'_>,
    plan: &Plan,
    spec: &Spec,
    figure: &str,
    sites: &[Site],
    method: &str,
    check: impl Fn(&Site, &Value) -> bool,
) {
    per_site_with(session, plan, (spec, figure), sites, (method, at), check);
}

/// [`per_site`] with the params `params` builds from the document's URI and
/// the site.
fn per_site_with(
    session: &mut Session<'_>,
    plan: &Plan,
    (spec, figure): (&Spec, &str),
    sites: &[Site],
    (method, params): (&str, impl Fn(&str, &Site) -> Value),
    check: impl Fn(&Site, &Value) -> bool,
) {
    for round in 0..plan.rounds {
        for site in sites {
            let outcome = match session.open(&site.file) {
                Ok(uri) => {
                    let response = session.request(method, params(&uri, site));
                    judge::judge(response, to_last_byte(spec), |a| check(site, a))
                }
                Err(e) => failed(&e),
            };
            session.record(spec, figure, round, outcome);
        }
    }
}

/// Send the whole-document request `method` for `doc` after an edit, or
/// record `cached` when nothing changed since its last send (REQ-3952).
fn whole_document(
    session: &mut Session<'_>,
    doc: &mut Doc,
    method: &str,
    params: Value,
) -> Option<Result<Response>> {
    if let Err(e) = doc.bump(session) {
        return Some(Err(e));
    }
    if session.repeats(method, &doc.uri) {
        let _ = session.request(method, params);
        return None;
    }
    Some(session.request(method, params))
}

/// Run the whole-document request `method` for each of `files`, `per_file`
/// times a round, each after an edit, and record each answer under `figure`.
fn per_document(
    session: &mut Session<'_>,
    plan: &Plan,
    (spec, figure): (&Spec, &str),
    files: &[&Path],
    per_file: usize,
    (method, params): (&str, impl Fn(&Doc) -> Value),
    check: impl Fn(&Value) -> bool,
) {
    let mut docs: Vec<Result<Doc>> = files.iter().map(|f| Doc::open(session, f)).collect();
    for round in 0..plan.rounds {
        for doc in &mut docs {
            for _ in 0..per_file {
                let outcome = match doc {
                    Ok(doc) => {
                        let params = params(doc);
                        match whole_document(session, doc, method, params) {
                            Some(response) => judge::judge(response, to_last_byte(spec), &check),
                            None => (Outcome::Cached, None),
                        }
                    }
                    Err(e) => failed(e),
                };
                session.record(spec, figure, round, outcome);
            }
        }
    }
    for doc in docs.iter_mut().flatten() {
        doc.restore(session);
    }
}

/// An open document whose text the scenario tracks, so it can edit it
/// through `didChange` and put it back.
struct Doc {
    uri: String,
    path: std::path::PathBuf,
    original: String,
    text: String,
}

impl Doc {
    /// Open `path`, or send its text on disk again when it is open already,
    /// so the server's text and the scenario's agree.
    fn open(session: &mut Session<'_>, path: &Path) -> Result<Doc> {
        let original =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let opened = session
            .client
            .version(&super::super::session::file_uri(path));
        let uri = session.open(path)?;
        let mut doc = Doc {
            uri,
            path: path.to_path_buf(),
            text: original.clone(),
            original,
        };
        if opened.is_some() {
            let text = doc.original.clone();
            doc.replace(session, text)?;
        }
        Ok(doc)
    }

    /// Replace the whole text through `didChange`, returning the instant the
    /// edit's first byte went out.
    fn replace(&mut self, session: &mut Session<'_>, text: String) -> Result<Instant> {
        let at = session.client.change(&self.uri, json!([{"text": text}]))?;
        self.text = text;
        Ok(at)
    }

    /// An edit that leaves every position the facts name in place: one
    /// newline added at the end, or taken away again.
    fn bump(&mut self, session: &mut Session<'_>) -> Result<Instant> {
        let text = if self.text == self.original {
            format!("{}\n", self.original)
        } else {
            self.original.clone()
        };
        self.replace(session, text)
    }

    /// Put the original text back when an edit changed it.
    fn restore(&mut self, session: &mut Session<'_>) {
        if self.text != self.original {
            let text = self.original.clone();
            let _ = self.replace(session, text);
        }
    }

    /// The range from the text's start to its end.
    fn whole_range(&self) -> Value {
        let end = text::position(&self.text, self.text.len());
        text::lsp_range(vlie_bench_harness::facts::schema::Pos(0, 0), end)
    }
}

/// Up to `count` of `items`, the first, the last and evenly spaced ones
/// between, as the position rule takes sites (REQ-3951).
fn evenly<T: Clone>(items: &[T], count: usize) -> Vec<T> {
    let n = items.len();
    match (n, count) {
        (0, _) | (_, 0) => Vec::new(),
        _ if count >= n => items.to_vec(),
        (_, 1) => vec![items[0].clone()],
        _ => (0..count)
            .map(|i| items[i * (n - 1) / (count - 1)].clone())
            .collect(),
    }
}

/// The text of `site`'s file on disk, from the scratch clone.
fn file_text(site: &Site) -> Option<String> {
    std::fs::read_to_string(&site.file).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::servers::session::tests::Fixture;

    fn plan() -> Plan {
        Plan {
            rounds: 1,
            positions: 2,
            ..Plan::default()
        }
    }

    /// A server that is gone crashed, whatever the scenario did first: no
    /// file drops out and no sample counts as the server's error (REQ-3944).
    #[test]
    fn every_scenario_of_a_dead_server_records_a_crash() {
        let decl = json!({"k": "decl", "file": "A.java", "kind": "class", "name": "A",
            "owner": "p", "sym": "p.A", "name_range": [0, 6, 0, 7], "range": [0, 0, 2, 1],
            "access": "public", "static": false, "top": true});
        let fixture = Fixture::new(&[("A.java", "class A {\n\n}\n")], &[decl]);
        let capabilities = json!({"documentSymbolProvider": true, "workspaceSymbolProvider": true,
            "documentFormattingProvider": true, "foldingRangeProvider": true,
            "inlayHintProvider": true});
        let mut session = fixture.dead_session(capabilities);
        for group in ['H', 'J', 'K', 'L'] {
            run(group, &mut session, &plan());
        }
        for id in ["H1", "H2", "H3", "H6", "J1", "J4", "K1", "L1"] {
            assert_eq!(session.outcomes(id), [Outcome::Crashed], "{id}");
        }
    }

    #[test]
    fn evenly_takes_the_first_the_last_and_spaced_items() {
        let items: Vec<u32> = (0..10).collect();
        assert_eq!(evenly(&items, 4), vec![0, 3, 6, 9]);
        assert_eq!(evenly(&items, 1), vec![0]);
        assert_eq!(evenly(&items[..2], 5), vec![0, 1]);
        assert!(evenly(&items, 0).is_empty());
    }
}
