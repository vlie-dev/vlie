// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Facts lines as the oracle writes them, with the fields a test doesn't
//! state filled in.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use vlie_bench_harness::facts::Facts;
use vlie_bench_harness::facts::positions::{Expected, Location, Site, Target};
use vlie_bench_harness::facts::schema::{Pos, Span};

/// `base` with the fields of `with` over it.
pub(crate) fn with(mut base: Value, with: Value) -> Value {
    let Value::Object(fields) = with else {
        panic!("an object of fields");
    };
    for (key, value) in fields {
        base[&key] = value;
    }
    base
}

pub(crate) fn summary() -> Value {
    json!({"k": "summary", "project": "p", "jdk": "25", "files": 1, "compilations": 1,
        "errors": 0, "unresolved": 0, "max_unresolved": 0})
}

/// The facts of `lines` and a summary, for the project `/p`.
pub(crate) fn facts(lines: &[Value]) -> Facts {
    let text: String = lines
        .iter()
        .chain([&summary()])
        .map(|line| format!("{line}\n"))
        .collect();
    Facts::parse(Path::new("/p"), &text).expect("facts parse")
}

pub(crate) fn file(name: &str, lines: u32, chars: u32) -> Value {
    json!({"k": "file", "file": name, "module": ":", "compilation": "main",
        "lines": lines, "chars": chars})
}

/// A declaration of `sym` whose name starts at `line`, column 4.
pub(crate) fn decl(kind: &str, name: &str, sym: &str, line: u32) -> Value {
    json!({"k": "decl", "file": "A.java", "kind": kind, "name": name, "owner": "p",
        "sym": sym, "name_range": [line, 4, line, 5], "range": [line, 0, line, 40],
        "access": "public", "static": false, "top": false})
}

/// A reference in `A.java` at `line`, column 8, to a symbol of `A.java`.
pub(crate) fn source_ref(target_kind: &str, sym: &str, line: u32) -> Value {
    json!({"k": "ref", "file": "A.java", "range": [line, 8, line, 9], "name": "n",
        "sym": sym, "target_kind": target_kind, "origin": "source",
        "target_file": "A.java", "qualified": false, "ctx": "other"})
}

/// A reference to a symbol the project doesn't declare.
pub(crate) fn outside_ref(target_kind: &str, sym: &str, origin: &str, line: u32) -> Value {
    json!({"k": "ref", "file": "A.java", "range": [line, 8, line, 9], "name": "n",
        "sym": sym, "target_kind": target_kind, "origin": origin,
        "qualified": false, "ctx": "other"})
}

/// A call in `A.java` at `line` of the method `callee` of `A.java`.
pub(crate) fn call(callee: &str, line: u32) -> Value {
    json!({"k": "call", "file": "A.java", "range": [line, 8, line, 11], "callee": callee,
        "callee_kind": "method", "callee_file": "A.java", "name": "run", "ctx": "call",
        "paren": [line, 12], "args": [], "overloads": 1})
}

pub(crate) fn path(name: &str) -> PathBuf {
    Path::new("/p").join(name)
}

pub(crate) fn location(name: &str, range: Span) -> Location {
    Location {
        file: path(name),
        range,
    }
}

pub(crate) fn positions(sites: &[Site]) -> Vec<Pos> {
    sites.iter().map(|s| s.position).collect()
}

pub(crate) fn target(site: &Site) -> &Target {
    match &site.expected {
        Expected::Target(target) => target,
        other => panic!("expected a target, got {other:?}"),
    }
}
