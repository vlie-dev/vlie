// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The lines of a facts file, read from lines the oracle wrote.

use std::path::Path;

use serde_json::{Value, json};
use vlie_bench_harness::facts::Facts;
use vlie_bench_harness::facts::schema::{Fact, Pos, Span};

use super::support::{summary, with};

/// Lines `JavacOracle.java` wrote under JDK 27, one of each kind and with
/// each optional field.
const CAPTURED: &str = include_str!("../fixtures/facts-oracle-lines.jsonl");

/// The fields the oracle leaves out when a fact has none, by kind.
const OPTIONAL: &[(&str, &[&str])] = &[
    (
        "decl",
        &["type", "var", "annotations", "overrides", "overridden"],
    ),
    ("comment", &["inside"]),
    ("ref", &["target_file", "class", "type", "type_sym"]),
    ("call", &["caller", "callee_file", "paren"]),
    ("import", &["sym", "types"]),
];

/// The counts a summary has only for a kind the project has.
const KIND_COUNTS: &[&str] = &[
    "file",
    "decl",
    "block",
    "comment",
    "ref",
    "select",
    "scope",
    "super",
    "call",
    "import",
    "lit",
    "tag",
    "label",
    "diag",
    "scan_failures",
];

fn captured() -> impl Iterator<Item = Value> {
    CAPTURED
        .lines()
        .map(|line| serde_json::from_str(line).expect("a captured line is JSON"))
}

fn kind(line: &Value) -> &str {
    line["k"].as_str().expect("a kind")
}

fn reads(line: &Value) -> bool {
    serde_json::from_str::<Fact>(&line.to_string()).is_ok()
}

fn optional(line: &Value, field: &str) -> bool {
    let kind = kind(line);
    (kind == "summary" && KIND_COUNTS.contains(&field))
        || OPTIONAL
            .iter()
            .any(|(k, fields)| *k == kind && fields.contains(&field))
}

#[test]
fn every_kind_the_oracle_writes_is_read_and_written_back_the_same() {
    let mut kinds = Vec::new();
    for line in captured() {
        let fact: Fact = serde_json::from_str(&line.to_string())
            .unwrap_or_else(|error| panic!("{error}: {line}"));
        assert_eq!(serde_json::to_value(&fact).unwrap(), line);
        kinds.push(kind(&line).to_string());
    }
    kinds.sort();
    kinds.dedup();
    assert_eq!(
        kinds,
        [
            "block", "call", "comment", "decl", "diag", "file", "import", "label", "lit", "ref",
            "scope", "select", "summary", "super", "tag",
        ]
    );
}

#[test]
fn a_line_without_a_field_the_oracle_always_writes_is_rejected() {
    for line in captured() {
        for field in line.as_object().unwrap().keys() {
            let mut cut = line.clone();
            cut.as_object_mut().unwrap().remove(field);
            assert_eq!(reads(&cut), optional(&line, field), "{field} of {line}");
        }
    }
}

#[test]
fn a_line_with_a_field_the_oracle_never_writes_is_rejected() {
    for line in captured() {
        for value in [json!(1), json!("x")] {
            let extra = with(line.clone(), json!({"extra": value}));
            assert!(!reads(&extra), "{extra}");
        }
    }
    for line in [
        json!({"k": "token", "file": "A.java"}),
        json!({"file": "A.java", "range": [0, 0, 0, 1]}),
    ] {
        assert!(!reads(&line), "{line}");
    }
}

#[test]
fn an_object_inside_a_line_has_exactly_its_fields() {
    let nested = [
        ("decl", "overridden", "origin"),
        ("import", "types", "range"),
    ];
    for (of, list, field) in nested {
        let line = captured()
            .find(|line| kind(line) == of && line.get(list).is_some())
            .unwrap();
        let mut missing = line.clone();
        missing[list][0].as_object_mut().unwrap().remove(field);
        assert!(!reads(&missing), "{missing}");
        let mut extra = line;
        extra[list][0]["extra"] = json!(1);
        assert!(!reads(&extra), "{extra}");
    }
}

#[test]
fn a_position_or_a_range_has_exactly_its_numbers() {
    for (line, field, good) in [("tag", "at", 2), ("lit", "range", 4)] {
        let line = captured().find(|l| kind(l) == line).unwrap();
        for length in [good - 1, good + 1] {
            let mut bad = line.clone();
            bad[field] = json!(vec![1; length]);
            assert!(!reads(&bad), "{bad}");
        }
        let mut negative = line;
        negative[field][0] = json!(-1);
        assert!(!reads(&negative), "{negative}");
    }
}

#[test]
fn positions_order_by_line_before_column() {
    assert!(Pos(1, 9) < Pos(2, 0));
    assert!(Pos(2, 0) < Pos(2, 1));
    let span = Span(1, 2, 3, 4);
    assert_eq!((span.start(), span.end()), (Pos(1, 2), Pos(3, 4)));
}

#[test]
fn a_rejected_line_is_named_by_its_number_with_blank_lines_counted() {
    let text = format!("{}\n\n  \n{{\"k\":\"lit\"}}\n", summary());
    let error = Facts::parse(Path::new("/p"), &text).unwrap_err();
    assert!(error.to_string().starts_with("facts line 4:"), "{error}");
}

#[test]
fn each_captured_fact_is_kept_under_its_kind() {
    let facts = Facts::parse(Path::new("/p"), CAPTURED).unwrap();
    let count = |k: &str| captured().filter(|line| kind(line) == k).count();
    for (k, found) in [
        ("file", facts.files().len()),
        ("decl", facts.decls().len()),
        ("block", facts.blocks().len()),
        ("comment", facts.comments().len()),
        ("ref", facts.refs().len()),
        ("select", facts.selects().len()),
        ("scope", facts.scopes().len()),
        ("super", facts.supers().len()),
        ("call", facts.calls().len()),
        ("import", facts.imports().len()),
        ("lit", facts.lits().len()),
        ("tag", facts.tags().len()),
        ("label", facts.labels().len()),
        ("diag", facts.diags().len()),
    ] {
        assert_eq!(found, count(k), "{k}");
    }
    assert_eq!(facts.summary().project, "proj");
}

#[test]
fn rebased_facts_name_the_copy_and_keep_the_content() {
    let facts = Facts::parse(Path::new("/p"), CAPTURED).unwrap();
    let copy = facts.rebased(Path::new("/copy"));
    assert_eq!(copy.root(), Path::new("/copy"));
    assert_eq!(copy.absolute("A.java"), Path::new("/copy/A.java"));
    assert_eq!(copy.decls(), facts.decls());
    assert_ne!(copy, facts);
}

#[test]
fn a_path_outside_the_project_stays_whole() {
    let facts = Facts::parse(Path::new("/p"), CAPTURED).unwrap();
    for (path, spelled) in [
        ("/p/src/A.java", "src/A.java"),
        ("/q/A.java", "/q/A.java"),
        ("/pp/A.java", "/pp/A.java"),
    ] {
        assert_eq!(facts.relative(Path::new(path)), spelled, "{path}");
    }
}
