// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::sample::METHODS;
use super::*;
use crate::facts::Facts;

/// A corpus under a directory named `build` still has files to measure;
/// only a `build` directory inside the project is skipped.
#[test]
fn a_measured_file_skips_only_the_projects_own_build_directory() {
    let tmp = std::env::temp_dir().join(format!("vlie-bench-{}", std::process::id()));
    let project = tmp.join("build/project");
    std::fs::create_dir_all(project.join("src")).unwrap();
    std::fs::create_dir_all(project.join("build")).unwrap();
    std::fs::write(project.join("src/A.java"), "class A {}\n").unwrap();
    std::fs::write(project.join("build/B.java"), "class B {}\nclass C {}\n").unwrap();

    let found = measured_file(&project, "java");
    std::fs::remove_dir_all(&tmp).unwrap();

    assert_eq!(found, Some(project.join("src/A.java")));
}

/// The server's configuration request takes one value per item asked.
#[test]
fn a_configuration_request_is_answered_per_item() {
    let request = json!({
        "id": 3,
        "method": "workspace/configuration",
        "params": {"items": [{"section": "vlie"}, {"section": "java"}]}
    });
    assert_eq!(reply_to(&request), json!([null, null]));
    let other = json!({"id": 4, "method": "window/workDoneProgress/create"});
    assert_eq!(reply_to(&other), Value::Null);
}

#[test]
fn a_file_uri_is_absolute_and_encoded() {
    let dir = std::env::temp_dir().join("vlie bench dir");
    std::fs::create_dir_all(&dir).unwrap();
    let uri = file_uri(&dir);
    assert!(uri.starts_with("file:///"), "{uri}");
    assert!(uri.ends_with("vlie%20bench%20dir"), "{uri}");
}

/// The private-symbol request asks only where the measured file uses a
/// private member or a local, against 20 ms (REQ-3900).
#[test]
fn a_private_symbol_position_comes_from_the_facts_in_the_20_ms_class() {
    let decl = |file: &str, kind: &str, name: &str, line: u32, access: &str| {
        json!({"k": "decl", "file": file, "kind": kind, "name": name, "owner": "p.A",
            "sym": name, "name_range": [line, 4, line, 5], "range": [line, 0, line, 9],
            "access": access, "static": false, "top": false})
    };
    let used = |file: &str, kind: &str, name: &str, line: u32| {
        json!({"k": "ref", "file": file, "range": [line, 8, line, 9], "name": name,
            "sym": name, "target_kind": kind, "target_file": file, "origin": "project",
            "qualified": false, "ctx": "other"})
    };
    let lines = [
        decl("A.java", "field", "hidden", 1, "private"),
        decl("A.java", "method", "shown", 2, "public"),
        decl("A.java", "local", "x", 3, "package"),
        decl("B.java", "field", "other", 1, "private"),
        used("A.java", "method", "shown", 5),
        used("A.java", "field", "hidden", 6),
        used("A.java", "local", "x", 7),
        used("B.java", "field", "other", 8),
        json!({"k": "summary", "project": "p", "jdk": "25", "files": 2, "errors": 0,
            "unresolved": 0, "max_unresolved": 0}),
    ];
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    let facts = Facts::parse(Path::new("/p"), &text).unwrap();

    let chosen = facts.private_symbol_positions(Path::new("/p/A.java"), 20);
    assert_eq!(chosen, [Pos(6, 8), Pos(7, 8)]);
    let class = METHODS
        .iter()
        .find(|(name, _, _)| *name == PRIVATE_REFERENCES)
        .map(|&(_, class, _)| class)
        .unwrap();
    assert_eq!(class.budget(), Some(0.020));
}

#[test]
fn a_percentile_is_the_sample_at_its_rank() {
    let samples = [5.0, 1.0, 3.0, 2.0, 4.0];
    assert_eq!(percentile(&samples, 0.5), 3.0);
    assert_eq!(percentile(&samples, 0.95), 5.0);
}

/// One lookup that errs, finds nothing or answers elsewhere leaves the record
/// with its count and no private-references latency (REQ-3900).
#[test]
fn a_failed_private_lookup_leaves_no_private_latency_in_the_record() {
    let uri = "file:///p/A.java";
    let here = json!({"line": 6, "character": 8});
    let place = |uri: &str, line: u32| {
        json!({"uri": uri, "range": {"start": {"line": line, "character": 8},
            "end": {"line": line, "character": 9}}})
    };
    let found = Ok(json!([place(uri, 6), place(uri, 7)]));
    let figures_after = |answer: &std::result::Result<Value, Value>| {
        let mut run = Run {
            sampled: Sampled::default(),
            cold_start: 0.0,
            warm_up: 0.0,
            index: 0.0,
            keystrokes: vec![0.0],
            tokens: Vec::new(),
        };
        let request = (PRIVATE_REFERENCES, Class::PrivateReferences);
        run.sampled.keep(request, 0.001, &found, uri, &here);
        run.sampled.keep(request, 0.001, answer, uri, &here);
        ProjectRecord {
            name: "p".to_string(),
            figures: figures(&[run]),
        }
    };
    let failed = |record: &ProjectRecord| record.figure(FAILED_LOOKUPS).unwrap().samples.clone();
    let p95 = format!("p95 {PRIVATE_REFERENCES}");

    let good = figures_after(&found);
    assert_eq!(failed(&good), [0.0]);
    assert!(good.figure(&p95).is_some());

    for answer in [
        Err(json!({"code": -32603})),
        Ok(Value::Null),
        Ok(json!([])),
        Ok(json!([place("file:///p/B.java", 6)])),
        Ok(json!([place(uri, 6), place("file:///p/B.java", 6)])),
        Ok(json!([place(uri, 7)])),
    ] {
        let record = figures_after(&answer);
        assert_eq!(failed(&record), [1.0], "{answer:?}");
        assert!(record.figure(&p95).is_none(), "{answer:?}");
    }
}

#[test]
fn only_the_private_symbol_budget_excludes_its_bound() {
    assert!(!Class::PrivateReferences.over(0.019_999));
    assert!(Class::PrivateReferences.over(0.020));
    assert!(!Class::Syntax.over(0.020));
    assert!(!Class::Workspace.over(60.0));
}

/// Semantic tokens are measured on the file nearest 1,000 lines, and on
/// none when every file is far from it.
#[test]
fn a_tokens_file_is_the_one_nearest_a_thousand_lines() {
    let project = std::env::temp_dir().join(format!("vlie-bench-tokens-{}", std::process::id()));
    std::fs::create_dir_all(&project).unwrap();
    for (name, lines) in [
        ("Small", 100),
        ("Near", 960),
        ("Far", 1_090),
        ("Huge", 3_000),
    ] {
        std::fs::write(project.join(format!("{name}.kt")), "//\n".repeat(lines)).unwrap();
    }

    let found = tokens::tokens_file(&project, "kt");
    let none = tokens::tokens_file(&project, "java");
    std::fs::remove_dir_all(&project).unwrap();

    assert_eq!(found, Some(project.join("Near.kt")));
    assert_eq!(none, None);
}
