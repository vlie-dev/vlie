// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The verdicts of the gate on records, and the soak against a test server.

use super::*;
use crate::bench::lsp::sources::source_files;
use crate::bench::record::{Conditions, ProjectRecord};

fn record(last: f64) -> Record {
    let mut figures = vec![
        Figure::new("cold start: syntax answer", Unit::Seconds, vec![0.1]),
        Figure::new(
            "keystroke: p95 reparse and syntax answer",
            Unit::Seconds,
            vec![0.001],
        ),
    ];
    for &(method, class, _) in sample::METHODS {
        if class.budget().is_some() {
            figures.push(Figure::new(
                format!("p95 {method}"),
                Unit::Seconds,
                vec![0.001],
            ));
        }
    }
    for &(name, budget) in tokens::ROWS {
        if budget.is_some() {
            figures.push(Figure::new(
                format!("p95 {name}"),
                Unit::Seconds,
                vec![0.001],
            ));
        }
    }
    for window in 1..=EDITS / WINDOW {
        figures.push(Figure::new(
            format!("soak completion p95 window {window}"),
            Unit::Seconds,
            vec![0.001],
        ));
        figures.push(Figure::new(
            memory_figure(window),
            Unit::Bytes,
            vec![if window == EDITS / WINDOW {
                last
            } else {
                1000.0
            }],
        ));
    }
    figures.extend(growth(&figures));
    Record {
        kind: "lsp-gate".into(),
        label: "test".into(),
        gated: true,
        conditions: Conditions::current("release", None, false),
        projects: vec![ProjectRecord {
            language: None,
            invalid_reason: None,
            name: "test (java)".into(),
            figures,
        }],
    }
}

/// Takes the growth from the windows again, after a test changed them.
fn regrow(record: &mut Record) {
    let figures = &mut record.projects[0].figures;
    figures.retain(|figure| figure.name != GROWTH);
    figures.extend(growth(figures));
}

#[test]
fn nightly_gate_rejects_twenty_percent_growth() {
    assert!(evaluate(&record(1100.0), &[], &[]).0);
    assert!(!evaluate(&record(1200.0), &[], &[]).0);
}

/// The gate reads the growth that the record has, and the session with the
/// largest one decides.
#[test]
fn nightly_gate_judges_the_recorded_growth_of_every_session() {
    let growth_of = |samples: Vec<f64>| {
        let mut measured = record(1000.0);
        let figures = &mut measured.projects[0].figures;
        figures.retain(|figure| figure.name != GROWTH);
        figures.push(growth_figure(samples));
        evaluate(&measured, &[], &[])
    };
    assert!(growth_of(vec![2.0, 10.0]).0);
    let (passed, summary) = growth_of(vec![2.0, 12.0, 3.0]);
    assert!(!passed);
    assert!(
        summary.contains("| soak RSS growth (%) | 12.00 | 10.00 | FAIL |"),
        "{summary}"
    );
    let (passed, summary) = growth_of(Vec::new());
    assert!(!passed);
    assert!(
        summary.contains("| soak RSS growth (%) | missing |"),
        "{summary}"
    );
}

#[test]
fn nightly_gate_omits_only_ineligible_token_rows() {
    let mut measured = record(1000.0);
    let project = &mut measured.projects[0];
    project.figures.retain(|figure| {
        !tokens::ROWS
            .iter()
            .any(|(name, _)| figure.name == format!("p95 {name}"))
    });
    let ineligible = vec![project.name.clone()];
    let (passed, summary) = evaluate(&measured, &[], &ineligible);
    assert!(passed);
    for (name, _) in tokens::ROWS {
        assert!(!summary.contains(name));
    }
    let (passed, summary) = evaluate(&measured, &[], &[]);
    assert!(!passed);
    for (name, budget) in tokens::ROWS {
        if budget.is_some() {
            assert!(summary.contains(&format!("| {name} | missing |")));
        }
    }
}

/// Without token rows, a project passes only when its selection read
/// every source and none has the size. A selection that failed is a
/// failure and exempts nothing.
#[test]
fn nightly_gate_fails_on_a_failed_source_selection() {
    let mut measured = record(1000.0);
    let project = &mut measured.projects[0];
    project.figures.retain(|figure| {
        !tokens::ROWS
            .iter()
            .any(|(name, _)| figure.name == format!("p95 {name}"))
    });
    let project = project.name.clone();
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("Short.java"), "class Short {}\n").unwrap();
    let missing = tmp.path().join("missing");
    let select = |dir: &Path, gate: bool| {
        let mut gaps = Gaps::default();
        let file = gaps
            .selected(&project, gate, source_files(dir, "java"))
            .map(|found| {
                let sources = found?;
                gaps.tokens_file(&project, &sources)
                    .map(Path::to_path_buf)
            });
        (file, gaps)
    };

    let (file, gaps) = select(tmp.path(), true);
    assert_eq!(file.unwrap(), None);
    assert_eq!(gaps.without_tokens, std::slice::from_ref(&project));
    assert!(evaluate(&measured, &gaps.failures, &gaps.without_tokens).0);

    let (file, gaps) = select(&missing, true);
    assert_eq!(file.unwrap(), None);
    assert!(gaps.without_tokens.is_empty());
    assert_eq!(gaps.failures.len(), 1, "{:?}", gaps.failures);
    assert!(gaps.failures[0].starts_with(&project));
    let (passed, summary) = evaluate(&measured, &gaps.failures, &gaps.without_tokens);
    assert!(!passed);
    assert!(summary.contains(&format!("| {} | missing |", tokens::DELTA_WARM)));

    // A run nothing gates has no use for a partial record.
    assert!(select(&missing, false).0.is_err());
}

#[test]
fn nightly_gate_rejects_missing_and_slow_samples() {
    let mut measured = record(1000.0);
    let name = format!("p95 {}", tokens::DELTA_WARM);
    measured.projects[0]
        .figures
        .iter_mut()
        .find(|f| f.name == name)
        .unwrap()
        .samples = vec![0.006];
    assert!(!evaluate(&measured, &[], &[]).0);
    measured = record(1000.0);
    let name = format!("p95 {}", tokens::COMPUTE_COLD);
    let figure = measured.projects[0]
        .figures
        .iter_mut()
        .find(|f| f.name == name)
        .unwrap();
    figure.samples = vec![0.019_999];
    assert!(evaluate(&measured, &[], &[]).0);
    measured.projects[0]
        .figures
        .iter_mut()
        .find(|f| f.name == name)
        .unwrap()
        .samples = vec![0.020];
    assert!(!evaluate(&measured, &[], &[]).0);
    measured.projects[0].figures.retain(|f| f.name != name);
    assert!(!evaluate(&measured, &[], &[]).0);
    measured = record(1000.0);
    let name = "p95 textDocument/references (private)";
    let figures = &mut measured.projects[0].figures;
    figures.iter_mut().find(|f| f.name == name).unwrap().samples = vec![0.020];
    assert!(!evaluate(&measured, &[], &[]).0);
    measured.projects[0].figures.retain(|f| f.name != name);
    assert!(!evaluate(&measured, &[], &[]).0);
}

#[test]
fn documented_rename_refusals_pass_but_real_errors_fail() {
    use super::sample::tests::test_server;
    let uri = "file:///Box.java";
    for (error, passes) in [
        (
            json!({"code": -32803,
                "message":"can't rename a library declaration or its override"}),
            true,
        ),
        (
            json!({"code": -32803,"message":"can't rename before the workspace is analyzed"}),
            false,
        ),
        (json!({"code": -32603,"message":"internal error"}), false),
    ] {
        let mut first = true;
        let measured = sample::sample(
            &mut test_server(move |request| {
                if request["method"] == "textDocument/prepareRename" && first {
                    first = false;
                    Err(error.clone())
                } else {
                    Ok(serde_json::Value::Null)
                }
            }),
            uri,
            "class Box { String name; }",
            20,
            &[],
            Some(uri),
        )
        .unwrap();
        let mut input = record(1000.0);
        let method = "textDocument/prepareRename";
        assert_eq!(measured.samples[method].len(), if passes { 3 } else { 2 });
        input.projects[0].figures.push(Figure::new(
            report::errors_figure(method),
            Unit::Count,
            vec![measured.errors.get(method).copied().unwrap_or(0) as f64],
        ));
        assert_eq!(evaluate(&input, &[], &[]).0, passes);
    }
}

#[test]
fn kotlin_and_java_sites_ignore_long_headers() {
    use super::sample::tests::test_server;
    let dir = tempfile::tempdir().unwrap();
    let kotlin = dir.path().join("A.kt");
    let java = dir.path().join("A.java");
    let header = format!(
        "/* https://example.org/license */\npackage demo\nimport {}\n",
        (0..30)
            .map(|i| format!("segment{i}"))
            .collect::<Vec<_>>()
            .join(".")
    );
    let kt = format!("{header}fun test(value: String) {{\n    value.length\n}}\n");
    let jv = format!(
        "{}class A {{ void test(String value) {{\n    value.length();\n}} }}\n",
        header
            .replace("package demo\n", "package demo;\n")
            .replace("segment29\n", "segment29;\n")
    );
    std::fs::write(&kotlin, &kt).unwrap();
    std::fs::write(&java, &jv).unwrap();
    let facts = [
        json!({"k":"block","file":"A.java","kind":"method","range":[3,34,5,1],"head":[3,10]}),
        json!({"k":"select","file":"A.java","pos":[4,10],"kind":"member",
            "receiver":"java.lang.String","receiver_kind":"param","name":"length",
            "name_range":[4,10,4,16],"members":["length"]}),
        json!({"k":"summary","project":"test","jdk":"25","files":1,"errors":0,
            "unresolved":0,"max_unresolved":0}),
    ]
    .iter()
    .map(ToString::to_string)
    .collect::<Vec<_>>()
    .join("\n");
    let java_sites = crate::facts::Facts::parse(dir.path(), &facts)
        .unwrap()
        .soak_member_sites(20);
    for (file, sites) in [(&java, java_sites), (&kotlin, kotlin_sites(&kotlin, &kt))] {
        let mut client = test_server(|request| {
            assert_eq!(
                request["params"]["position"],
                json!({"line":4,"character":10})
            );
            Ok(json!([{"label":"length"}]))
        });
        let target = completion_site(&mut client, &super::super::file_uri(file), &sites).unwrap();
        assert_eq!(target.position, Pos(4, 10));
        assert_eq!(target.label, "length");
    }
}

#[test]
fn failed_soak_completion_reports_the_cause() {
    let now = Instant::now();
    for (result, expected) in [
        (
            Err(json!({"code": -32801, "message": "project changed"})),
            "project changed",
        ),
        (Ok(json!([])), "expected label missing"),
    ] {
        let response = Response {
            result,
            sent: now,
            first: now,
            last: now,
        };
        let mut samples = vec![Vec::new()];
        let error = collect_completions(&mut samples, vec![(0, Ok(response))], "length")
            .unwrap_err()
            .to_string();
        assert!(error.contains(expected), "{error}");
        assert!(error.contains("window 1 for length"), "{error}");
        assert!(samples[0].is_empty());
    }
}

#[test]
fn failed_soak_retains_finished_windows() {
    use super::sample::tests::test_server;
    let mut client = test_server(|_| Ok(json!([{"label":"length"}])));
    let target = SoakTarget {
        uri: "file:///A.java".into(),
        position: Pos(0, 10),
        label: "length".into(),
    };
    client.open(&target.uri, "java", "value.length()").unwrap();
    let mut figures = Vec::new();
    let result = soak_edits(
        &mut client,
        &target,
        Duration::ZERO,
        WINDOW * 2,
        |window| {
            if window == 1 {
                Ok(1000)
            } else {
                anyhow::bail!("injected missing RSS")
            }
        },
        &mut figures,
    );
    assert!(result.is_err());
    assert!(figures.iter().any(|f| f.name == memory_figure(1)));
    assert!(
        figures
            .iter()
            .any(|f| f.name == "soak completion p95 window 1")
    );
    assert!(!figures.iter().any(|f| f.name == memory_figure(2)));
}

#[test]
fn formatting_hover_and_missing_windows_fail_the_gate() {
    for (name, value) in [
        ("p95 textDocument/formatting", 0.100),
        ("p95 textDocument/hover", 0.101),
    ] {
        let mut measured = record(1000.0);
        measured.projects[0]
            .figures
            .iter_mut()
            .find(|f| f.name == name)
            .unwrap()
            .samples = vec![value];
        assert!(!evaluate(&measured, &[], &[]).0);
    }
    let mut measured = record(1000.0);
    measured.projects[0]
        .figures
        .retain(|f| f.name != memory_figure(5));
    regrow(&mut measured);
    assert!(!evaluate(&measured, &[], &[]).0);
}

#[test]
fn full_soak_gates_a_twenty_percent_rss_increase() {
    use super::sample::tests::test_server;
    let mut client = test_server(|_| Ok(json!([{"label":"length"}])));
    let target = SoakTarget {
        uri: "file:///A.java".into(),
        position: Pos(0, 10),
        label: "length".into(),
    };
    client.open(&target.uri, "java", "value.length()").unwrap();
    let mut figures = Vec::new();
    soak_edits(
        &mut client,
        &target,
        Duration::ZERO,
        EDITS,
        |window| Ok(if window == EDITS / WINDOW { 1200 } else { 1000 }),
        &mut figures,
    )
    .unwrap();
    assert_eq!(figures.len(), 2 * EDITS / WINDOW);
    let mut measured = record(1000.0);
    for figure in figures
        .into_iter()
        .filter(|figure| figure.unit == Unit::Bytes)
    {
        let stored = measured.projects[0]
            .figures
            .iter_mut()
            .find(|f| f.name == figure.name)
            .unwrap();
        *stored = figure;
    }
    regrow(&mut measured);
    assert!(!evaluate(&measured, &[], &[]).0);
}
