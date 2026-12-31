// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Group H: document symbols on the largest and the smallest file, and
//! workspace symbol by exact name, prefix, abbreviation and broad queries.

use serde_json::json;

use crate::bench::record::Unit;
use crate::bench::servers::Plan;
use crate::bench::servers::catalog::{self, Spec};
use crate::bench::servers::judge::{self, satisfies};
use crate::bench::servers::outcome::Outcome;
use crate::bench::servers::session::Session;
use crate::facts::check;
use crate::facts::positions::{Category, Expected, Site};

use super::text::{abbreviation, count};
use super::{document, offered, per_document, to_last_byte};

pub(super) fn run(session: &mut Session<'_>, plan: &Plan) {
    let largest = session.facts.largest_file(u32::MAX);
    let smallest = session.facts.smallest_class_file();
    document_symbols(session, plan, "H1", largest);
    document_symbols(session, plan, "H2", smallest);
    let types = session.facts.positions(Category::TopLevelType, usize::MAX);
    let exact = super::evenly(&types, plan.positions);
    workspace_symbol(session, plan, "H3", spec_title("H3"), &exact, |n| {
        Some(n.to_string())
    });
    workspace_symbol(session, plan, "H4", spec_title("H4"), &exact, |n| {
        (n.chars().count() > 3).then(|| n.chars().take(3).collect())
    });
    let abbreviated: Vec<Site> = types
        .iter()
        .filter(|s| abbreviation(&name(s)).is_some())
        .cloned()
        .collect();
    let abbreviated = super::evenly(&abbreviated, plan.positions);
    workspace_symbol(
        session,
        plan,
        "H5",
        spec_title("H5"),
        &abbreviated,
        abbreviation,
    );
    broad_queries(session, plan, &types);
    workspace_symbol(
        session,
        plan,
        "H7",
        "workspace symbol, exact name, after indexed",
        &exact,
        |n| Some(n.to_string()),
    );
}

fn spec_title(id: &str) -> &'static str {
    catalog::find(id).map_or("", |s| s.title)
}

/// The simple name a top-level type site expects.
fn name(site: &Site) -> String {
    match &site.expected {
        Expected::Target(t) => t.name.clone(),
        _ => String::new(),
    }
}

/// H1 and H2: document symbols on one file, `plan.positions` times a round,
/// each after an edit, expecting every name the file declares.
fn document_symbols(session: &mut Session<'_>, plan: &Plan, id: &str, file: Option<Site>) {
    let Some(spec) = offered(session, id) else {
        return;
    };
    let Some(site) = file else {
        return;
    };
    per_document(
        session,
        plan,
        (spec, spec.title),
        &[site.file.as_path()],
        plan.positions,
        ("textDocument/documentSymbol", |d: &super::Doc| {
            document(&d.uri)
        }),
        |a| satisfies("textDocument/documentSymbol", &site.expected, a),
    );
}

/// Workspace symbol with the query `query` makes of each site's type name,
/// expecting that type; a site whose name gives no query has no site.
fn workspace_symbol(
    session: &mut Session<'_>,
    plan: &Plan,
    id: &str,
    figure: &str,
    sites: &[Site],
    query: impl Fn(&str) -> Option<String>,
) {
    let Some(spec) = offered(session, id) else {
        return;
    };
    for round in 0..plan.rounds {
        for site in sites {
            let Some(query) = query(&name(site)) else {
                session.record(spec, figure, round, (Outcome::NoSite, None));
                continue;
            };
            let response = session.request("workspace/symbol", json!({"query": query}));
            let outcome = judge::judge(response, to_last_byte(spec), |a| {
                check::symbols_contain(a, &[name(site)]).passed
            });
            session.record(spec, figure, round, outcome);
        }
    }
}

/// H6: the empty query and the one-letter query most type names start
/// with, passing on an answer that holds a symbol, with each answer's count
/// recorded beside the time.
fn broad_queries(session: &mut Session<'_>, plan: &Plan, types: &[Site]) {
    let Some(spec) = offered(session, "H6") else {
        return;
    };
    let letter = most_common_initial(types);
    for (figure, query) in [
        ("workspace symbol, empty query".to_string(), String::new()),
        (format!("workspace symbol, broad query `{letter}`"), letter),
    ] {
        for round in 0..plan.rounds {
            let response = session.request("workspace/symbol", json!({"query": query}));
            let found = response
                .as_ref()
                .ok()
                .and_then(|r| r.result.as_ref().ok())
                .map(count);
            let outcome = judge::judge(response, to_last_byte(spec), |a| count(a) > 0);
            session.record(spec, &figure, round, outcome);
            if let Some(found) = found {
                record_count(session, spec, &figure, found);
            }
        }
    }
}

fn record_count(session: &mut Session<'_>, spec: &Spec, figure: &str, found: usize) {
    session.record_once_in(
        spec.id,
        &format!("{figure}, result count"),
        Unit::Count,
        found as f64,
    );
}

/// The lowercase letter the most type names start with.
fn most_common_initial(types: &[Site]) -> String {
    let mut counts = std::collections::BTreeMap::new();
    for site in types {
        if let Some(c) = name(site).chars().next() {
            *counts.entry(c.to_ascii_lowercase()).or_insert(0usize) += 1;
        }
    }
    counts
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
        .map_or_else(|| "a".to_string(), |(c, _)| c.to_string())
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::bench::servers::session::tests::Fixture;

    /// REQ-3943: the empty query asks for every symbol and the letter for
    /// those most types start with, so no symbol answers neither.
    #[test]
    fn a_broad_query_passes_only_with_a_symbol() {
        let decl = json!({"k": "decl", "file": "A.java", "kind": "class", "name": "A",
            "owner": "p", "sym": "p.A", "name_range": [0, 6, 0, 7], "range": [0, 0, 0, 10],
            "access": "public", "static": false, "top": true});
        let fixture = Fixture::new(&[("A.java", "class A {}")], &[decl]);
        let types = fixture.facts.positions(Category::TopLevelType, usize::MAX);
        let plan = Plan {
            rounds: 1,
            ..Plan::default()
        };
        let outcomes = |answer: Value| {
            let offered = json!({"workspaceSymbolProvider": true});
            let mut session = fixture.session(offered, move |_| Some(Ok(answer.clone())));
            broad_queries(&mut session, &plan, &types);
            session.outcomes("H6")
        };
        // The number of symbols is a row of its own, which always passes.
        assert!(outcomes(json!([])).contains(&Outcome::Failed));
        assert!(outcomes(Value::Null).contains(&Outcome::Failed));
        let symbol = json!([{"name": "A", "kind": 5, "location": {"uri": "file:///p/A.java"}}]);
        assert_eq!(outcomes(symbol), [Outcome::Passed]);
    }

    /// REQ-4012: a name of three letters is its own prefix, so its site is
    /// recorded as one with nothing to ask.
    #[test]
    fn a_name_too_short_for_a_prefix_has_no_site() {
        let decl = json!({"k": "decl", "file": "A.java", "kind": "class", "name": "App",
            "owner": "p", "sym": "p.App", "name_range": [0, 6, 0, 9], "range": [0, 0, 0, 12],
            "access": "public", "static": false, "top": true});
        let fixture = Fixture::new(&[("A.java", "class App {}")], &[decl]);
        let offered = json!({"workspaceSymbolProvider": true});
        let mut session = fixture.session(offered, |_| Some(Ok(json!([{"name": "App"}]))));
        let plan = Plan {
            rounds: 1,
            positions: 1,
            ..Plan::default()
        };
        run(&mut session, &plan);
        assert_eq!(session.outcomes("H4"), [Outcome::NoSite]);
        assert_eq!(session.outcomes("H3"), [Outcome::Passed]);
    }
}
