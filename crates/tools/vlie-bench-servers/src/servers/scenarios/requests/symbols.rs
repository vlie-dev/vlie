// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Group H: document symbols on the largest and the smallest file, and
//! workspace symbol by exact name, prefix, abbreviation and broad queries.

use serde_json::{Value, json};

use crate::servers::Plan;
use crate::servers::catalog::{self, Spec};
use crate::servers::session::Session;
use vlie_bench_harness::facts::check;
use vlie_bench_harness::facts::positions::{Category, Expected, Site};
use vlie_bench_harness::judge::{self, satisfies};
use vlie_bench_harness::outcome::Outcome;
use vlie_bench_harness::record::Unit;

use super::{document, offered, per_document, to_last_byte};
use vlie_bench_harness::lsp_client::answers::abbreviation;

pub fn run(session: &mut Session<'_>, plan: &Plan) {
    let largest = session.facts.largest_file(u32::MAX);
    let smallest = session.facts.smallest_class_file();
    document_symbols(session, plan, "H1", largest);
    document_symbols(session, plan, "H2", smallest);
    let types = session.facts.positions(Category::TopLevelType, usize::MAX);
    let exact = super::evenly(&types, plan.positions);
    workspace_symbol(session, plan, "H3", spec_title("H3"), &exact, |n| {
        Some(n.to_string())
    });
    workspace_symbol(session, plan, "H4", spec_title("H4"), &exact, prefix_query);
    let abbreviated: Vec<Site> = types
        .iter()
        .filter(|s| abbreviation(&type_name(s)).is_some())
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

/// H4's query: the first three letters of `name`, or `None` when the name is
/// no longer than that and so is its own prefix.
pub fn prefix_query(name: &str) -> Option<String> {
    (name.chars().count() > 3).then(|| name.chars().take(3).collect())
}

/// H6: whether a broad query's answer holds a symbol at all.
pub fn holds_a_symbol(answer: &Value) -> bool {
    check::list_count(answer) > 0
}

/// The simple name a top-level type site expects.
fn type_name(site: &Site) -> String {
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
            let Some(query) = query(&type_name(site)) else {
                session.record(spec, figure, round, (Outcome::NoSite, None));
                continue;
            };
            let response = session.request("workspace/symbol", json!({"query": query}));
            let outcome = judge::judge(response, to_last_byte(spec), |a| {
                check::symbols_contain(a, &[type_name(site)]).passed
            });
            session.record(spec, figure, round, outcome);
        }
    }
}

/// H6: the empty query and the one-letter query most type names start
/// with, passing on an answer that holds a symbol, with each answer's count
/// recorded beside the time.
pub fn broad_queries(session: &mut Session<'_>, plan: &Plan, types: &[Site]) {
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
                .map(check::list_count);
            let outcome = judge::judge(response, to_last_byte(spec), holds_a_symbol);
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

/// The lowercase letter the most type names start with, the first in order
/// among equals, and `a` with no type.
pub fn most_common_initial(types: &[Site]) -> String {
    let mut counts = std::collections::BTreeMap::new();
    for site in types {
        if let Some(c) = type_name(site).chars().next() {
            *counts.entry(c.to_ascii_lowercase()).or_insert(0usize) += 1;
        }
    }
    counts
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
        .map_or_else(|| "a".to_string(), |(c, _)| c.to_string())
}
