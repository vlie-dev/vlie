// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Group L: inlay hints and code lenses with their resolve requests, and
//! inline values. A hint list is judged against javac's `var` declarations,
//! a lens list against the file's test methods, inline values against the
//! locals used in the range, and a resolve on the property it fills in.

use std::path::{Path, PathBuf};

use anyhow::Result;
use rustc_hash::FxHashMap;
use serde_json::{Value, json};

use crate::servers::Plan;
use crate::servers::catalog::{self, Spec};
use crate::servers::session::Session;
use vlie_bench_harness::facts::check;
use vlie_bench_harness::facts::documents::VarHint;
use vlie_bench_harness::facts::positions::{Category, Site};
use vlie_bench_harness::facts::schema::Pos;
use vlie_bench_harness::judge::{self, failed};
use vlie_bench_harness::outcome::Outcome;
use vlie_bench_harness::record::Unit;

use super::text::lsp_range;
use super::{
    Doc, document, not_offered, nothing_to_resolve, offered, offers_option, to_last_byte,
    whole_document,
};

/// The lines on each side of a local's use that L5 asks inline values for.
const INLINE_VALUE_LINES: u32 = 5;

pub(super) fn run(session: &mut Session<'_>, plan: &Plan) {
    let hints = Listing {
        list: "L1",
        resolve: "L2",
        capability: "inlayHintProvider",
        method: "textDocument/inlayHint",
        resolve_method: "inlayHint/resolve",
    };
    let var_files = session.facts.var_files(plan.positions);
    let expected: FxHashMap<PathBuf, Vec<VarHint>> = var_files
        .iter()
        .map(|e| (e.file.clone(), e.expected.clone()))
        .collect();
    let judging = if var_files.is_empty() {
        Judging::unchecked(
            source_files(session, plan),
            "no `var` declaration in the project",
        )
    } else {
        Judging {
            files: var_files.into_iter().map(|e| e.file).collect(),
            rule: None,
            count_figure: "hints in the list",
            check: Box::new(move |file, a| {
                let found = check::hints_cover(a, expected.get(file).map_or(&[], Vec::as_slice));
                (found.passed, found.count as f64)
            }),
        }
    };
    run_listing(
        session,
        plan,
        &hints,
        &judging,
        |hint| Some(hint.clone()),
        |a| a.get("label").is_some(),
    );
    let lenses = Listing {
        list: "L3",
        resolve: "L4",
        capability: "codeLensProvider",
        method: "textDocument/codeLens",
        resolve_method: "codeLens/resolve",
    };
    let test_files = session.facts.test_files(plan.positions);
    let tests: FxHashMap<PathBuf, usize> = test_files
        .iter()
        .map(|e| (e.file.clone(), e.expected))
        .collect();
    let judging = if test_files.is_empty() {
        Judging::unchecked(
            test_files_first(session, plan),
            "no test method in the project",
        )
    } else {
        Judging {
            files: test_files.into_iter().map(|e| e.file).collect(),
            rule: Some("at least one lens per test method"),
            count_figure: "lenses beyond one per test method",
            check: Box::new(move |file, a| {
                let lenses = check::list_count(a);
                let methods = tests.get(file).copied().unwrap_or(0);
                (lenses >= methods, lenses as f64 - methods as f64)
            }),
        }
    };
    run_listing(
        session,
        plan,
        &lenses,
        &judging,
        |lens| lens.get("command").is_none().then(|| lens.clone()),
        |a| a.get("command").is_some_and(Value::is_object),
    );
    inline_values(session, plan);
}

/// A whole-document list request and the request that resolves one of its
/// items.
struct Listing {
    list: &'static str,
    resolve: &'static str,
    capability: &'static str,
    method: &'static str,
    resolve_method: &'static str,
}

/// The files a list request runs on and how its answer on each is judged.
struct Judging {
    files: Vec<PathBuf>,
    /// The rule the figure names after the scenario's title, when the title
    /// alone doesn't state it.
    rule: Option<&'static str>,
    /// The figure each passing answer's number is recorded under.
    count_figure: &'static str,
    check: ListCheck,
}

/// Whether a list answer on a file passes, and the number to record.
type ListCheck = Box<dyn Fn(&Path, &Value) -> (bool, f64)>;

impl Judging {
    /// `files` with nothing to judge against, passing on a list or `null`,
    /// under a figure that says why.
    fn unchecked(files: Vec<PathBuf>, why: &'static str) -> Judging {
        Judging {
            files,
            rule: Some(why),
            count_figure: "items in the list",
            check: Box::new(|_, a| (a.is_array() || a.is_null(), check::list_count(a) as f64)),
        }
    }

    /// The figure a list answer is recorded under.
    fn figure(&self, spec: &Spec) -> String {
        match self.rule {
            Some(rule) => format!("{}, {rule}", spec.title),
            None => spec.title.to_string(),
        }
    }
}

/// The position rule's spread of the project's files.
fn source_files(session: &Session<'_>, plan: &Plan) -> Vec<PathBuf> {
    session
        .facts
        .positions(Category::SourceFile, plan.positions)
        .into_iter()
        .map(|s| s.file)
        .collect()
}

/// Code lenses gather on tests, so with no annotated test method L3 asks on
/// files under a `test` directory first, then on the spread of other files.
fn test_files_first(session: &Session<'_>, plan: &Plan) -> Vec<PathBuf> {
    let all = session.facts.positions(Category::SourceFile, usize::MAX);
    let root = session.facts.root();
    let is_test = |s: &Site| {
        s.file
            .strip_prefix(root)
            .unwrap_or(&s.file)
            .components()
            .any(|c| c.as_os_str() == "test")
    };
    let tests: Vec<Site> = all.iter().filter(|s| is_test(s)).cloned().collect();
    let chosen = if tests.is_empty() { all } else { tests };
    super::evenly(&chosen, plan.positions)
        .into_iter()
        .map(|s| s.file)
        .collect()
}

/// L1 and L3: the list on each file after an edit, judged by `judging`, then
/// L2 and L4: resolve the first item `pick` accepts, judged by `resolved`.
fn run_listing(
    session: &mut Session<'_>,
    plan: &Plan,
    listing: &Listing,
    judging: &Judging,
    pick: impl Fn(&Value) -> Option<Value>,
    resolved: impl Fn(&Value) -> bool,
) {
    let Some(spec) = offered(session, listing.list) else {
        if let Some(resolve) = catalog::find(listing.resolve) {
            not_offered(session, resolve, resolve.title);
        }
        return;
    };
    let resolve = catalog::find(listing.resolve).filter(|r| {
        let offers = offers_option(session, listing.capability, "/resolveProvider");
        if !offers {
            not_offered(session, r, r.title);
        }
        offers
    });
    let mut docs: Vec<Result<Doc>> = judging
        .files
        .iter()
        .map(|f| Doc::open(session, f))
        .collect();
    let mut resolved_any = false;
    for round in 0..plan.rounds {
        for doc in &mut docs {
            let doc = match doc {
                Ok(doc) => doc,
                Err(e) => {
                    session.record(spec, &judging.figure(spec), round, failed(e));
                    continue;
                }
            };
            let item = list_once(session, spec, listing, judging, doc, round, &pick);
            if let (Some(resolve), Some(item)) = (resolve, item) {
                let response = session.request(listing.resolve_method, item);
                let outcome = judge::judge(response, false, &resolved);
                session.record(resolve, resolve.title, round, outcome);
                resolved_any = true;
            }
        }
    }
    if let (Some(resolve), false) = (resolve, resolved_any) {
        nothing_to_resolve(session, resolve, "no item to resolve");
    }
    for doc in docs.iter_mut().flatten() {
        doc.restore(session);
    }
}

/// One list request on `doc`, recorded with its number when it passes, and
/// the item to resolve from it.
fn list_once(
    session: &mut Session<'_>,
    spec: &Spec,
    listing: &Listing,
    judging: &Judging,
    doc: &mut Doc,
    round: usize,
    pick: &impl Fn(&Value) -> Option<Value>,
) -> Option<Value> {
    let figure = judging.figure(spec);
    let mut params = document(&doc.uri);
    if listing.method == "textDocument/inlayHint" {
        params["range"] = doc.whole_range();
    }
    let Some(response) = whole_document(session, doc, listing.method, params) else {
        session.record(spec, &figure, round, (Outcome::Cached, None));
        return None;
    };
    let item = response
        .as_ref()
        .ok()
        .and_then(|r| r.result.as_ref().ok())
        .and_then(Value::as_array)
        .and_then(|items| items.iter().find_map(pick));
    let mut number = None;
    let outcome = judge::judge(response, to_last_byte(spec), |a| {
        let (passed, n) = (judging.check)(&doc.path, a);
        number = Some(n);
        passed
    });
    session.record(spec, &figure, round, outcome);
    if let (Outcome::Passed, Some(n)) = (outcome.0, number) {
        session.record_once_in(spec.id, judging.count_figure, Unit::Count, n);
    }
    item
}

/// L5: inline values for the ten lines around a local's use, stopped on the
/// use's line as a debugger stopped there asks them; passes when the answer
/// covers every local and parameter of the local's method used on those
/// lines up to the stop, declared before it and in scope there (REQ-4006,
/// REQ-9853), with the answer's entry count recorded beside it, and `null`
/// only when no name is expected.
fn inline_values(session: &mut Session<'_>, plan: &Plan) {
    let Some(spec) = offered(session, "L5") else {
        return;
    };
    let facts = session.facts;
    let sites = facts.positions(Category::LocalIdentifier, plan.positions);
    for round in 0..plan.rounds {
        for site in &sites {
            let (first, end) = inline_value_lines(site.position);
            let names = facts.inline_value_names(site, first..end);
            let mut count = None;
            let opened = session.open(&site.file).and_then(|uri| {
                let text = std::fs::read_to_string(&site.file)?;
                Ok((uri, text))
            });
            let outcome = match opened {
                Ok((uri, text)) => {
                    let stop_end = line_length(&text, site.position.line());
                    let params = inline_value_params(&uri, site.position, stop_end);
                    let response = session.request("textDocument/inlineValue", params);
                    judge::judge(response, to_last_byte(spec), |a| {
                        let found = check::inline_values_cover(a, &text, &names);
                        count = Some(found.count);
                        found.passed
                    })
                }
                Err(e) => failed(&e),
            };
            session.record(spec, spec.title, round, outcome);
            if let (Outcome::Passed, Some(count)) = (outcome.0, count) {
                session.record_once_in(spec.id, "values in the answer", Unit::Count, count as f64);
            }
        }
    }
}

/// The lines L5 asks about around `at`: from five before it to five after,
/// the end exclusive.
fn inline_value_lines(at: Pos) -> (u32, u32) {
    (
        at.line().saturating_sub(INLINE_VALUE_LINES),
        at.line() + INLINE_VALUE_LINES,
    )
}

/// The length of line `line` of `text` in UTF-16 code units, without its
/// line break.
fn line_length(text: &str, line: u32) -> u32 {
    text.split('\n').nth(line as usize).map_or(0, |l| {
        l.trim_end_matches('\r').encode_utf16().count() as u32
    })
}

/// The request for the lines around `at`, stopped on `at`'s line, which is
/// `stop_end` UTF-16 units long.
fn inline_value_params(uri: &str, at: Pos, stop_end: u32) -> Value {
    let (first, end) = inline_value_lines(at);
    let range = lsp_range(Pos(first, 0), Pos(end, 0));
    let stopped = lsp_range(Pos(at.line(), 0), Pos(at.line(), stop_end));
    json!({"textDocument": {"uri": uri}, "range": range,
        "context": {"frameId": 0, "stoppedLocation": stopped}})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::servers::session::tests::Fixture;

    /// REQ-3944: a server that crashed gave no item to resolve because it
    /// crashed, not because it offers none.
    #[test]
    fn a_dead_server_s_resolves_are_crashes() {
        let fixture = Fixture::new(&[("A.java", "class A {}\n")], &[]);
        let resolves = json!({"resolveProvider": true});
        let mut session = fixture
            .dead_session(json!({"inlayHintProvider": resolves, "codeLensProvider": resolves}));
        let plan = Plan {
            rounds: 1,
            positions: 1,
            ..Plan::default()
        };
        run(&mut session, &plan);
        for id in ["L1", "L2", "L3", "L4"] {
            assert_eq!(session.outcomes(id), [Outcome::Crashed], "{id}");
        }
    }

    /// REQ-4006: the request asks about five lines on each side, stopped on
    /// the site's line alone, as a debugger stopped there sends it.
    #[test]
    fn inline_values_ask_about_five_lines_on_each_side_stopped_on_one() {
        assert_eq!(inline_value_lines(Pos(12, 4)), (7, 17));
        assert_eq!(inline_value_lines(Pos(2, 0)), (0, 7));
        let params = inline_value_params("file:///a", Pos(12, 4), 30);
        assert_eq!(params["range"]["start"]["line"], 7);
        assert_eq!(params["range"]["end"]["line"], 17);
        assert_eq!(
            params["context"]["stoppedLocation"],
            lsp_range(Pos(12, 0), Pos(12, 30))
        );
    }
}
