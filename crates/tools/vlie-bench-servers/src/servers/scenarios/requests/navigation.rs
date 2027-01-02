// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Group G: definition, type definition, implementation, references,
//! highlights and the call and type hierarchies, each judged against the
//! declarations and references javac resolved.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::servers::Plan;
use crate::servers::catalog::{self, Spec};
use crate::servers::session::Session;
use vlie_bench_harness::facts::check;
use vlie_bench_harness::facts::positions::{Category, Expected, Site};
use vlie_bench_harness::facts::schema::Pos;
use vlie_bench_harness::judge::{self, failed, satisfies};
use vlie_bench_harness::outcome::Outcome;

use super::{at, file_text, judge_since, not_offered, offered, per_site, to_last_byte};
use vlie_bench_harness::lsp_client::answers::{first_uri, offset, uri_kind, uri_names_class};

pub(super) fn run(session: &mut Session<'_>, plan: &Plan) {
    definition(session, plan);
    outside_definition(session, plan, "G2", Category::LibraryType);
    outside_definition(session, plan, "G3", Category::JdkType);
    type_definition(session, plan);
    implementation(session, plan);
    references(session, plan);
    highlight(session, plan);
    call_hierarchy(session, plan);
    type_hierarchy(session, plan);
}

/// G1: definition at a method call, a local, a field and a type, each its
/// own figure.
fn definition(session: &mut Session<'_>, plan: &Plan) {
    let Some(spec) = offered(session, "G1") else {
        return;
    };
    for (category, kind) in [
        (Category::CallSite, "method"),
        (Category::LocalIdentifier, "local"),
        (Category::FieldIdentifier, "field"),
        (Category::TypeName, "type"),
    ] {
        let sites = session.facts.positions(category, plan.positions);
        let figure = format!("{}, {kind}", spec.title);
        per_site(
            session,
            plan,
            spec,
            &figure,
            &sites,
            "textDocument/definition",
            |site, a| satisfies("textDocument/definition", &site.expected, a),
        );
    }
}

/// G2 and G3: definition of a library or JDK type, passing when the
/// location's URI names the expected class; the figure names the URI's kind,
/// such as a source file, a class file or `jdt:`.
fn outside_definition(session: &mut Session<'_>, plan: &Plan, id: &str, category: Category) {
    let Some(spec) = offered(session, id) else {
        return;
    };
    let sites = session.facts.positions(category, plan.positions);
    for round in 0..plan.rounds {
        for site in &sites {
            let uri = match session.open(&site.file) {
                Ok(uri) => uri,
                Err(e) => {
                    session.record(spec, spec.title, round, failed(&e));
                    continue;
                }
            };
            let response = session.request("textDocument/definition", at(&uri, site));
            let figure = outside_figure(
                spec.title,
                response.as_ref().ok().and_then(|r| r.result.as_ref().ok()),
            );
            let outcome = judge::judge(response, false, |a| names_class(a, &site.expected));
            session.record(spec, &figure, round, outcome);
        }
    }
}

/// G2 and G3: whether the answer's first location names the class the site
/// uses.
pub fn names_class(answer: &Value, expected: &Expected) -> bool {
    let Expected::Target(target) = expected else {
        return false;
    };
    let class = target.class_name.as_deref().unwrap_or_default();
    first_uri(answer).is_some_and(|uri| uri_names_class(uri, class))
}

/// The figure of a definition outside the project: `title`, with the kind of
/// URI the answer names when it names one.
fn outside_figure(title: &str, answer: Option<&Value>) -> String {
    match answer.and_then(first_uri) {
        Some(uri) => format!("{title} ({})", uri_kind(uri)),
        None => title.to_string(),
    }
}

/// G4: whether the answer is the expected type's declaration.
pub fn at_declaration(answer: &Value, expected: &Expected) -> bool {
    match expected {
        Expected::Target(target) => target
            .location
            .as_ref()
            .is_some_and(|l| check::location_matches(answer, l)),
        _ => false,
    }
}

/// Up to `count` of `sites`, those with the most implementors first.
pub fn most_implemented(mut sites: Vec<Site>, count: usize) -> Vec<Site> {
    sites.sort_by_key(|s| match &s.expected {
        Expected::Implementors(classes) => std::cmp::Reverse(classes.len()),
        _ => std::cmp::Reverse(0),
    });
    sites.truncate(count);
    sites
}

/// G4: type definition at a variable of a project interface type, and
/// declaration at a local, where offered.
fn type_definition(session: &mut Session<'_>, plan: &Plan) {
    let Some(spec) = catalog::find("G4") else {
        return;
    };
    let figure = format!("{}: type definition", spec.title);
    if session.offers("typeDefinitionProvider") {
        let sites = session
            .facts
            .positions(Category::InterfaceTypedVariable, plan.positions);
        per_site(
            session,
            plan,
            spec,
            &figure,
            &sites,
            "textDocument/typeDefinition",
            |site, a| at_declaration(a, &site.expected),
        );
    } else {
        not_offered(session, spec, &figure);
    }
    let figure = format!("{}: declaration", spec.title);
    if session.offers("declarationProvider") {
        let sites = session
            .facts
            .positions(Category::LocalIdentifier, plan.positions);
        per_site(
            session,
            plan,
            spec,
            &figure,
            &sites,
            "textDocument/declaration",
            |site, a| satisfies("textDocument/declaration", &site.expected, a),
        );
    } else {
        not_offered(session, spec, &figure);
    }
}

/// G5: implementation at the project interfaces with the most
/// implementors, most first, expecting every implementor.
fn implementation(session: &mut Session<'_>, plan: &Plan) {
    let Some(spec) = offered(session, "G5") else {
        return;
    };
    let mut sites = session
        .facts
        .positions(Category::InterfaceWithImplementors, usize::MAX);
    sites = most_implemented(sites, plan.positions);
    per_site(
        session,
        plan,
        spec,
        spec.title,
        &sites,
        "textDocument/implementation",
        |site, a| satisfies("textDocument/implementation", &site.expected, a),
    );
}

/// G6: references on a local, on a private method and on a widely used
/// public method whose name many project methods share.
fn references(session: &mut Session<'_>, plan: &Plan) {
    let Some(spec) = offered(session, "G6") else {
        return;
    };
    let locals = session
        .facts
        .positions(Category::LocalIdentifier, plan.positions);
    let private: Vec<Site> = session
        .facts
        .positions(Category::PrivateMember, usize::MAX)
        .into_iter()
        .filter(|s| file_text(s).is_some_and(|text| is_call(&text, s.position)))
        .collect();
    let private = super::evenly(&private, plan.positions);
    let common = common_name_sites(
        session.facts.positions(Category::PublicMember, usize::MAX),
        plan.positions,
    );
    for (kind, sites) in [
        ("local", locals),
        ("private method", private),
        ("common name", common),
    ] {
        let figure = format!("references, {kind}");
        references_at(session, plan, spec, &figure, &sites);
    }
}

fn references_at(
    session: &mut Session<'_>,
    plan: &Plan,
    spec: &Spec,
    figure: &str,
    sites: &[Site],
) {
    for round in 0..plan.rounds {
        for site in sites {
            let outcome = match session.open(&site.file) {
                Ok(uri) => {
                    let mut params = at(&uri, site);
                    params["context"] = json!({"includeDeclaration": true});
                    let response = session.request("textDocument/references", params);
                    judge::judge(response, to_last_byte(spec), |a| {
                        satisfies("textDocument/references", &site.expected, a)
                    })
                }
                Err(e) => failed(&e),
            };
            session.record(spec, figure, round, outcome);
        }
    }
}

/// Whether the identifier at `at` in `text` is followed by `(`, so it names a
/// method rather than a field.
pub fn is_call(text: &str, at: Pos) -> bool {
    let Some(start) = offset(text, at) else {
        return false;
    };
    let rest = &text[start..];
    let name_end = rest
        .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
        .unwrap_or(rest.len());
    rest[name_end..].trim_start().starts_with('(')
}

/// The uses of the public method name the most project methods declare,
/// its most referenced declarations first: a name such as `get`, where
/// references must tell the declarations apart.
pub fn common_name_sites(sites: Vec<Site>, count: usize) -> Vec<Site> {
    let mut declarations: BTreeMap<String, BTreeSet<_>> = BTreeMap::new();
    for site in &sites {
        if let Expected::Target(t) = &site.expected {
            declarations
                .entry(t.name.clone())
                .or_default()
                .insert(t.location.clone());
        }
    }
    let Some(name) = declarations
        .iter()
        .max_by(|a, b| a.1.len().cmp(&b.1.len()).then_with(|| b.0.cmp(a.0)))
        .map(|(name, _)| name.clone())
    else {
        return Vec::new();
    };
    let mut named: Vec<Site> = sites
        .into_iter()
        .filter(|s| matches!(&s.expected, Expected::Target(t) if t.name == name))
        .collect();
    named.sort_by_key(|s| match &s.expected {
        Expected::Target(t) => std::cmp::Reverse(t.occurrences.len()),
        _ => std::cmp::Reverse(0),
    });
    named.truncate(count);
    named
}

/// G7: document highlight at a local, expecting its every occurrence.
fn highlight(session: &mut Session<'_>, plan: &Plan) {
    let Some(spec) = offered(session, "G7") else {
        return;
    };
    let sites = session
        .facts
        .positions(Category::LocalIdentifier, plan.positions);
    per_site(
        session,
        plan,
        spec,
        spec.title,
        &sites,
        "textDocument/documentHighlight",
        |site, a| satisfies("textDocument/documentHighlight", &site.expected, a),
    );
}

/// G8: `prepareCallHierarchy` then `callHierarchy/incomingCalls`, timed
/// from the prepare request to the calls' last byte, expecting every call
/// javac found.
fn call_hierarchy(session: &mut Session<'_>, plan: &Plan) {
    let Some(spec) = offered(session, "G8") else {
        return;
    };
    let sites = session
        .facts
        .positions(Category::MethodWithCallers, plan.positions);
    hierarchy(
        session,
        plan,
        spec,
        &sites,
        (
            "textDocument/prepareCallHierarchy",
            "callHierarchy/incomingCalls",
        ),
    );
}

/// G9: `prepareTypeHierarchy` then `typeHierarchy/supertypes`, expecting
/// every direct supertype.
fn type_hierarchy(session: &mut Session<'_>, plan: &Plan) {
    let Some(spec) = offered(session, "G9") else {
        return;
    };
    let sites = session
        .facts
        .positions(Category::TypeHierarchy, plan.positions);
    hierarchy(
        session,
        plan,
        spec,
        &sites,
        (
            "textDocument/prepareTypeHierarchy",
            "typeHierarchy/supertypes",
        ),
    );
}

/// The item a prepare request's result gives the follow-up, or how the sample
/// ends without one.
pub fn first_item(prepared: &Result<Value, Value>) -> Result<Value, Outcome> {
    match prepared {
        Err(_) => Err(Outcome::Error),
        Ok(Value::Array(items)) if !items.is_empty() => Ok(items[0].clone()),
        Ok(_) => Err(Outcome::Failed),
    }
}

/// A prepare request and the follow-up on its first item, judged by the
/// follow-up's expectation.
fn hierarchy(
    session: &mut Session<'_>,
    plan: &Plan,
    spec: &Spec,
    sites: &[Site],
    (prepare, follow): (&str, &str),
) {
    for round in 0..plan.rounds {
        for site in sites {
            let outcome = hierarchy_at(session, site, prepare, follow);
            session.record(spec, spec.title, round, outcome);
        }
    }
}

fn hierarchy_at(
    session: &mut Session<'_>,
    site: &Site,
    prepare: &str,
    follow: &str,
) -> (Outcome, Option<f64>) {
    let uri = match session.open(&site.file) {
        Ok(uri) => uri,
        Err(e) => return failed(&e),
    };
    let prepared = match session.request(prepare, at(&uri, site)) {
        Ok(response) => response,
        Err(e) => return failed(&e),
    };
    let item = match first_item(&prepared.result) {
        Ok(item) => item,
        Err(outcome) => return (outcome, None),
    };
    let response = session.request(follow, json!({"item": item}));
    judge_since(prepared.sent, response, |a| {
        satisfies(follow, &site.expected, a)
    })
}
