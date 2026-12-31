// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Nightly release benchmark verdicts and editing-session measurements.

use std::fmt::Write as _;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Result, ensure};
use serde_json::json;

use super::sources::Gaps;
use super::{Class, REQUEST_TIMEOUT, percentile, report, sample, tokens};
use crate::bench::budgets::Budget;
use crate::bench::record::{Bound, Figure, Record, Unit};
use crate::bench::servers::sampler::{Sampler, resident_at};
use crate::bench::soak::{
    COMPLETION_EVERY, EDITS, PACE, WINDOW, space_edit,
};
use crate::bench::summary;
use crate::facts::check::completion_has;
use crate::facts::positions::{Expected, Site};
use crate::facts::schema::Pos;
use crate::lsp_client::{Client, InFlight, Response};
use vlie_common::SyntaxKind;
use vlie_parser::{ParseMode, SyntaxNode, parse_kotlin};

fn completion_figure(window: usize) -> String {
    format!("soak completion p95 window {window}")
}

fn memory_figure(window: usize) -> String {
    format!("soak RSS window {window}")
}

/// How far the soak's last RSS window is above its first, in percent. The
/// figure has no sample when a window is missing.
fn growth_figure(figures: &[Figure]) -> Figure {
    let windows: Option<Vec<f64>> = (1..=EDITS / WINDOW)
        .map(|window| {
            let name = memory_figure(window);
            let figure = figures.iter().find(|figure| figure.name == name)?;
            figure.samples.first().copied().filter(|&rss| rss > 0.0)
        })
        .collect();
    let growth = windows
        .as_deref()
        .and_then(|windows| Some((windows.first()?, windows.last()?)))
        .map(|(first, last)| 100.0 * (last - first) / first);
    Figure::new(
        "soak RSS growth",
        Unit::Percent,
        growth.into_iter().collect(),
    )
    .with_budget(Budget::MemoryGrowth.bound())
}

/// Complete the `figures` of a soak with the budgeted ones: the growth of its
/// memory, and a figure without a sample for each window that it didn't finish,
/// so a reader of the record sees what is missing.
pub(super) fn complete_soak(figures: &mut Vec<Figure>) {
    for window in 1..=EDITS / WINDOW {
        let name = completion_figure(window);
        if !figures.iter().any(|figure| figure.name == name) {
            figures.push(
                Figure::new(name, Unit::Seconds, Vec::new()).with_budget(Budget::Typing.bound()),
            );
        }
    }
    figures.push(growth_figure(figures));
}

/// Run the shared editing schedule on a validated Java or Kotlin member select.
pub(super) fn soak(
    client: &mut Client,
    opened_uri: &str,
    candidates: &[Site],
    sampler: &Sampler,
    figures: &mut Vec<Figure>,
) -> Result<()> {
    let target = completion_site(client, opened_uri, candidates)?;
    let mut previous_window = Instant::now();
    soak_edits(
        client,
        &target,
        PACE,
        EDITS,
        |window| {
            let at = Instant::now();
            let readings = sampler.samples();
            ensure!(
                readings.iter().any(|sample| sample.at > previous_window),
                "no new RSS sample in window {window}"
            );
            previous_window = at;
            resident_at(&readings, at).ok_or_else(|| anyhow::anyhow!("missing RSS window {window}"))
        },
        figures,
    )
}

struct SoakTarget {
    uri: String,
    position: Pos,
    label: String,
}

/// Kotlin navigation expressions are distinct from imports, packages and
/// comments. Select only inside executable function or lambda bodies.
pub(super) fn kotlin_sites(file: &Path, text: &str) -> Vec<Site> {
    let parse = parse_kotlin(text, ParseMode::Full);
    let root = SyntaxNode::new_root(parse.green().clone());
    root.descendants()
        .filter(|node| {
            matches!(
                node.kind(),
                SyntaxKind::KT_DOT_EXPR | SyntaxKind::KT_SAFE_ACCESS_EXPR
            ) && node.ancestors().any(|ancestor| {
                matches!(
                    ancestor.kind(),
                    SyntaxKind::KT_BLOCK | SyntaxKind::KT_LAMBDA_EXPR
                )
            })
        })
        .filter_map(|node| {
            let name = node
                .children()
                .find(|child| child.kind() == SyntaxKind::KT_NAME_REF)?;
            let token = name
                .children_with_tokens()
                .filter_map(|element| element.into_token())
                .find(|token| token.kind() == SyntaxKind::IDENT)?;
            let offset = usize::from(token.text_range().start());
            let here = sample::position(text, offset);
            let line = u32::try_from(here["line"].as_u64()?).ok()?;
            if !node.ancestors().any(|ancestor| {
                matches!(
                    ancestor.kind(),
                    SyntaxKind::KT_BLOCK | SyntaxKind::KT_LAMBDA_EXPR
                ) && sample::position(text, usize::from(ancestor.text_range().start()))["line"]
                    .as_u64()
                    .is_some_and(|start| start < u64::from(line))
            }) {
                return None;
            }
            Some(Site {
                file: file.to_path_buf(),
                position: Pos(line, u32::try_from(here["character"].as_u64()?).ok()?),
                expected: Expected::Label(token.text().to_string()),
            })
        })
        .collect()
}

/// Use Java's facts-derived member selects or Kotlin's syntax-derived sites,
/// checking the expected completion before any measured edit.
fn completion_site(
    client: &mut Client,
    opened_uri: &str,
    candidates: &[Site],
) -> Result<SoakTarget> {
    for site in candidates.iter().take(20) {
        let Expected::Label(label) = &site.expected else {
            continue;
        };
        let uri = super::file_uri(&site.file);
        let opened = uri != opened_uri;
        if opened {
            let text = std::fs::read_to_string(&site.file)?;
            let language = if site.file.extension().is_some_and(|ext| ext == "kt") {
                "kotlin"
            } else {
                "java"
            };
            client.open(&uri, language, &text)?;
        }
        let here = json!({"line": site.position.0, "character": site.position.1});
        let response = client.request(
            "textDocument/completion",
            json!({"textDocument": {"uri": uri}, "position": here}),
            REQUEST_TIMEOUT,
        )?;
        if response
            .result
            .as_ref()
            .is_ok_and(|answer| completion_has(answer, label))
        {
            return Ok(SoakTarget {
                uri,
                position: site.position,
                label: label.clone(),
            });
        }
        if opened {
            client.close(&uri)?;
        }
    }
    anyhow::bail!("no validated member-select completion site for the soak")
}

/// Record each completed RSS window immediately and retain completed latency
/// windows even if a later request or memory reading fails.
fn soak_edits(
    client: &mut Client,
    target: &SoakTarget,
    pace: Duration,
    edits: usize,
    mut rss: impl FnMut(usize) -> Result<u64>,
    figures: &mut Vec<Figure>,
) -> Result<()> {
    let started = Instant::now();
    let here = json!({"line": target.position.0, "character": target.position.1});
    let mut samples = vec![Vec::new(); edits / WINDOW];
    let mut flight = InFlight::new(REQUEST_TIMEOUT);
    let result = (|| -> Result<()> {
        for edit in 0..edits {
            let slot = started + pace * edit as u32;
            std::thread::sleep(slot.saturating_duration_since(Instant::now()));
            let (start, end, text) = space_edit(edit, target.position.0);
            let change = json!({"range": {
                "start": {"line": start.0, "character": start.1},
                "end": {"line": end.0, "character": end.1}
            }, "text": text});
            client.change(&target.uri, json!([change]))?;
            if (edit + 1) % COMPLETION_EVERY == 0 {
                flight.send(
                    client,
                    "textDocument/completion",
                    json!({"textDocument": {"uri": target.uri}, "position": here}),
                    edit / WINDOW,
                )?;
            }
            collect_completions(&mut samples, flight.harvest(client), &target.label)?;
            if (edit + 1) % WINDOW == 0 {
                let window = (edit + 1) / WINDOW;
                figures.push(Figure::new(
                    memory_figure(window),
                    Unit::Bytes,
                    vec![rss(window)? as f64],
                ));
            }
        }
        Ok(())
    })();
    let drained = collect_completions(&mut samples, flight.drain(client), &target.label);
    for (window, samples) in samples.iter().enumerate() {
        if samples.len() == WINDOW / COMPLETION_EVERY {
            figures.push(
                Figure::new(
                    completion_figure(window + 1),
                    Unit::Seconds,
                    vec![percentile(samples, 0.95)],
                )
                .with_budget(Budget::Typing.bound()),
            );
        }
    }
    result?;
    drained?;
    ensure!(
        samples
            .iter()
            .all(|samples| samples.len() == WINDOW / COMPLETION_EVERY),
        "missing soak completions"
    );
    Ok(())
}

fn collect_completions(
    samples: &mut [Vec<f64>],
    answers: Vec<(usize, Result<Response>)>,
    label: &str,
) -> Result<()> {
    let mut failure = None;
    for (window, answer) in answers {
        let response = match answer {
            Ok(response) => response,
            Err(error) => {
                failure.get_or_insert(error);
                continue;
            }
        };
        if !(response
            .result
            .as_ref()
            .is_ok_and(|answer| completion_has(answer, label)))
        {
            failure.get_or_insert_with(|| {
                anyhow::anyhow!(
                    "soak completion failed in window {} for {label}: {}",
                    window + 1,
                    match &response.result {
                        Ok(_) => "expected label missing".to_string(),
                        Err(error) => error.to_string(),
                    }
                )
            });
            continue;
        }
        samples[window].push(response.latency().as_secs_f64());
    }
    failure.map_or(Ok(()), Err)
}

/// Evaluate all recorded budgets, emitting the summary before failing CI.
pub(super) fn check(record: &Record, gaps: &Gaps) -> Result<()> {
    let (passed, summary) = evaluate(record, &gaps.failures, &gaps.without_tokens);
    summary::emit(&summary)?;
    ensure!(
        passed,
        "LSP benchmark budget breached or measurement missing"
    );
    Ok(())
}

fn evaluate(record: &Record, failures: &[String], without_tokens: &[String]) -> (bool, String) {
    let mut passed = failures.is_empty() && !record.projects.is_empty();
    let mut summary = String::new();
    let _ = writeln!(
        summary,
        "## LSP budgets\n\n{}\n\nLatency values are milliseconds. Memory growth is percent.\n\n\
         | Project | Scenario | Measured | Limit | Result |\n| --- | --- | ---: | ---: | --- |",
        record.conditions.describe()
    );
    for project in &record.projects {
        let mut row = |name: &str, measured: Option<f64>, limit: f64, over: bool| {
            passed &= !over;
            let measured = measured.map_or_else(|| "missing".to_string(), |v| format!("{v:.2}"));
            let verdict = if over { "FAIL" } else { "PASS" };
            let _ = writeln!(
                summary,
                "| {} | {name} | {measured} | {limit:.2} | {verdict} |",
                project.name
            );
        };
        // `failed` rejects a latency that would pass by its value alone.
        let mut latency = |name: &str, measured: Option<f64>, budget: Bound, failed: bool| {
            row(
                name,
                measured.map(|value| value * 1000.0),
                budget.limit * 1000.0,
                failed || measured.is_none_or(|value| !budget.admits(value)),
            );
        };
        for (name, budget) in [
            ("cold start: syntax answer", super::COLD_START_BUDGET),
            (
                "keystroke: p95 reparse and syntax answer",
                super::KEYSTROKE_BUDGET,
            ),
        ] {
            let measured = project.figure(name).and_then(Figure::stats).map(|s| s.max);
            latency(name, measured, budget, false);
        }
        for &(method, class, _) in sample::METHODS {
            if class == Class::PrivateReferences && project.name.ends_with("(kt)") {
                continue;
            }
            let Some(budget) = report::budget(method, class) else {
                continue;
            };
            let value = project
                .figure(&format!("p95 {method}"))
                .and_then(Figure::stats)
                .map(|s| s.max);
            let errors = project
                .figure(&report::errors_figure(method))
                .and_then(Figure::stats)
                .is_some_and(|s| s.max > 0.0);
            latency(method, value, budget, errors);
            if let Some(limit) = report::hard_limit(method) {
                latency("hover hard limit", value, limit, errors);
            }
        }
        for &(name, budget) in tokens::ROWS {
            if let Some(budget) = budget.filter(|_| !without_tokens.contains(&project.name)) {
                let measured = project
                    .figure(&format!("p95 {name}"))
                    .and_then(Figure::stats)
                    .map(|s| s.max);
                latency(name, measured, budget, false);
            }
        }
        for window in 1..=EDITS / WINDOW {
            let name = completion_figure(window);
            let measured = project.figure(&name).and_then(Figure::stats).map(|s| s.max);
            latency(&name, measured, Budget::Typing.bound(), false);
        }
        let growth = growth_figure(&project.figures);
        row(
            "soak RSS growth (%)",
            growth.measured(),
            Budget::MemoryGrowth.bound().limit,
            !growth.meets_budget(),
        );
    }
    for failure in failures {
        let _ = writeln!(summary, "\n- {failure}");
    }
    (passed, summary)
}

#[cfg(test)]
mod tests {
    use super::*;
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

    #[test]
    fn nightly_gate_rejects_twenty_percent_growth() {
        assert!(evaluate(&record(1100.0), &[], &[]).0);
        assert!(!evaluate(&record(1200.0), &[], &[]).0);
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
            let file = gaps.tokens_file(&project, gate, tokens::tokens_file(dir, "java"));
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
            let target =
                completion_site(&mut client, &super::super::file_uri(file), &sites).unwrap();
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
        assert!(!evaluate(&measured, &[], &[]).0);
    }
}
