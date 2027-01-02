// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One project, with a fact of each kind the request scenarios draw sites
//! from, and a scripted server that answers by method.

use serde_json::{Value, json};
use vlie_bench_harness::facts::positions::{Expected, Site};
use vlie_bench_harness::facts::positions::{Location, Target};
use vlie_bench_harness::facts::schema::{Pos, Span};
use vlie_bench_harness::lsp_client::answers::lsp_range;
use vlie_bench_harness::outcome::Outcome;
use vlie_bench_servers::servers::Plan;
use vlie_bench_servers::servers::record::ScenarioResult;
use vlie_bench_servers::servers::scenarios::requests::run;
use vlie_bench_servers_tests::Fixture;

pub const TEXT: &str = "package p;
import q.Widget;

interface Shape {
}

public class ShapeBox implements Shape {
    private Widget widget;
    // see https://example.org/doc
    void grow(Shape shape) {
        Widget local = widget;
        var total = shape;
        outer: for (;;) {
            break outer;
        }
        grow(total);
    }
}
";

fn decl(kind: &str, name: &str, owner: &str, sym: &str, name_range: Value, range: Value) -> Value {
    let mut fact = json!({"k": "decl", "file": "A.java", "kind": kind, "name": name, "owner": owner,
        "sym": sym, "access": "package", "static": false, "top": false});
    fact["name_range"] = name_range;
    fact["range"] = range;
    fact
}

fn reference(name: &str, sym: &str, kind: &str, range: Value, origin: &str) -> Value {
    let mut fact = json!({"k": "ref", "file": "A.java", "name": name,
        "sym": sym, "target_kind": kind, "origin": origin, "qualified": false, "ctx": "other"});
    fact["range"] = range;
    if origin == "source" {
        fact["target_file"] = json!("A.java");
    }
    fact
}

pub fn facts() -> Vec<Value> {
    let grow = "p.ShapeBox#grow(p.Shape)";
    let mut shape = decl(
        "interface",
        "Shape",
        "p",
        "p.Shape",
        json!([3, 10, 3, 15]),
        json!([3, 0, 4, 1]),
    );
    shape["top"] = json!(true);
    let mut class = decl(
        "class",
        "ShapeBox",
        "p",
        "p.ShapeBox",
        json!([6, 13, 6, 21]),
        json!([6, 0, 17, 1]),
    );
    class["top"] = json!(true);
    class["access"] = json!("public");
    let mut field = decl(
        "field",
        "widget",
        "p.ShapeBox",
        "p.ShapeBox#widget",
        json!([7, 19, 7, 25]),
        json!([7, 4, 7, 26]),
    );
    field["access"] = json!("private");
    let mut total = decl(
        "local",
        "total",
        grow,
        "total@11",
        json!([11, 12, 11, 17]),
        json!([11, 8, 11, 26]),
    );
    total["var"] = json!(true);
    total["type"] = json!("p.Shape");
    let mut method = decl(
        "method",
        "grow",
        "p.ShapeBox",
        grow,
        json!([9, 9, 9, 13]),
        json!([9, 4, 16, 5]),
    );
    method["annotations"] = json!(["org.junit.Test"]);
    let mut widget = reference(
        "Widget",
        "q.Widget",
        "class",
        json!([10, 8, 10, 14]),
        "classpath",
    );
    widget["class"] = json!("q.Widget");
    let mut used = reference(
        "total",
        "total@11",
        "local",
        json!([15, 13, 15, 18]),
        "source",
    );
    used["type"] = json!("p.Shape");
    vec![
        shape,
        class,
        field,
        method,
        decl(
            "param",
            "shape",
            grow,
            "shape@9",
            json!([9, 20, 9, 25]),
            json!([9, 14, 9, 25]),
        ),
        total,
        widget,
        used,
        reference("grow", grow, "method", json!([15, 8, 15, 12]), "source"),
        json!({"k": "call", "file": "A.java", "range": [15, 8, 15, 19], "callee": grow,
            "callee_kind": "method", "callee_file": "A.java", "name": "grow", "ctx": "call",
            "paren": [15, 12], "args": [[15, 13]], "overloads": 1}),
        json!({"k": "import", "file": "A.java", "name": "q.Widget", "static": false,
            "range": [1, 7, 1, 15], "sym": "q.Widget"}),
        json!({"k": "label", "file": "A.java", "name": "outer",
            "name_range": [12, 8, 12, 13], "uses": [[13, 18, 13, 23]]}),
        json!({"k": "comment", "file": "A.java", "range": [8, 4, 8, 36], "kind": "line",
            "urls": ["https://example.org/doc"]}),
        json!({"k": "block", "file": "A.java", "kind": "type", "range": [6, 39, 17, 1],
            "head": [6, 0]}),
        json!({"k": "block", "file": "A.java", "kind": "method", "range": [9, 27, 16, 5],
            "head": [9, 4]}),
    ]
}

pub fn fixture() -> Fixture {
    Fixture::new(&[("A.java", TEXT)], &facts())
}

/// A plan of one round of one position.
pub fn plan() -> Plan {
    Plan {
        rounds: 1,
        positions: 1,
        ..Plan::default()
    }
}

/// Group `group` on the project, against a server advertising `capabilities`
/// that answers each request with what `respond` gives its method.
pub fn group(
    group: char,
    capabilities: Value,
    respond: impl FnMut(&str, &Value) -> Value + Send + 'static,
) -> Vec<ScenarioResult> {
    group_with(group, capabilities, &plan(), respond)
}

pub fn group_with(
    group: char,
    capabilities: Value,
    plan: &Plan,
    mut respond: impl FnMut(&str, &Value) -> Value + Send + 'static,
) -> Vec<ScenarioResult> {
    let fixture = fixture();
    let mut session = fixture.session(capabilities, move |message| {
        let method = message["method"].as_str().unwrap_or_default();
        Some(Ok(respond(method, &message["params"])))
    });
    run(group, &mut session, plan);
    session.results().to_vec()
}

/// The outcomes of scenario `id`, sorted and each once.
pub fn outcomes(results: &[ScenarioResult], id: &str) -> Vec<Outcome> {
    let mut found: Vec<Outcome> = results
        .iter()
        .filter(|r| r.id == id && !r.figure.contains("(cold)"))
        .flat_map(|r| r.outcomes.0.keys().copied())
        .collect();
    found.sort();
    found.dedup();
    found
}

/// The figures of scenario `id`, in the order they were first recorded.
pub fn figures(results: &[ScenarioResult], id: &str) -> Vec<String> {
    results
        .iter()
        .filter(|r| r.id == id)
        .map(|r| r.figure.clone())
        .collect()
}

/// An LSP range from `(line, character)` to `(line, character)`.
pub fn range(from: (u32, u32), to: (u32, u32)) -> Value {
    lsp_range(Pos(from.0, from.1), Pos(to.0, to.1))
}

/// A text edit of `from..to` to `new_text`.
pub fn edit(from: (u32, u32), to: (u32, u32), new_text: &str) -> Value {
    json!({"range": range(from, to), "newText": new_text})
}

pub fn location(file: &str, span: (u32, u32, u32, u32)) -> Location {
    Location {
        file: file.into(),
        range: Span(span.0, span.1, span.2, span.3),
    }
}

/// A target named `name`, used at `uses`.
pub fn target(name: &str, class: Option<&str>, uses: Vec<Location>) -> Target {
    Target {
        name: name.to_string(),
        location: uses.first().cloned(),
        class_name: class.map(str::to_string),
        type_text: None,
        occurrences: uses,
    }
}

pub fn site(file: &str, at: (u32, u32), expected: Expected) -> Site {
    Site {
        file: file.into(),
        position: Pos(at.0, at.1),
        expected,
    }
}
