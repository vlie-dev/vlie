// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A server comparison's record and its printed report (SPC-0831, "Report
//! and record").
//!
//! The record is saved as `target/bench/<revision>-servers-<label>.json` and
//! never committed, like every benchmark record (ADR-0406).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::catalog;
use vlie_bench_harness::outcome::Tally;
use vlie_bench_harness::record::{Conditions, Stats, Unit};
use vlie_bench_harness::stats::{Distribution, Tail};

/// The conditions every server ran under, beside the run's own
/// (REQ-3936, REQ-3940, REQ-3941, REQ-3942).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ComparisonConditions {
    /// The JDK build every JVM-hosted server ran on.
    pub jdk: String,
    /// The maximum heap of every JVM-hosted server.
    pub heap: String,
    /// The garbage collector of every JVM-hosted server.
    pub collector: String,
    /// What the page cache held when each session started (REQ-3936).
    pub page_cache: String,
    /// The network state the timed runs started with.
    pub network: String,
    /// How positions were chosen from the facts (REQ-3951).
    pub position_rule: String,
    /// Runs per project and server.
    pub runs: usize,
}

/// One compared server, as it ran (REQ-3942).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct ServerConditions {
    pub id: String,
    pub name: String,
    pub version: String,
    /// The settings it received: `initializationOptions` and the answers to
    /// `workspace/configuration`.
    pub settings: Value,
    /// `self` when it imports the build at startup, `model` when it reads a
    /// model prepared before the run (REQ-3939).
    pub import: String,
    /// What it keeps between two sessions, and so what a cold and a warm
    /// figure of it start from (REQ-3937).
    pub persisted_state: String,
}

/// How a scenario's figure is summarized.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Kind {
    /// Many samples per run, pooled into a distribution (REQ-3948).
    PerRequest,
    /// One value per run, reported as the minimum with its spread
    /// (REQ-3950).
    PerRun,
}

/// One scenario's results for one server on one project.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct ScenarioResult {
    /// The catalog identifier, such as `E2`.
    pub id: String,
    /// What the figure measures.
    pub figure: String,
    /// The protocol event that starts the clock (REQ-3931).
    pub start: String,
    /// The protocol event that stops it (REQ-3931).
    pub stop: String,
    pub unit: Unit,
    pub kind: Kind,
    /// Each warm run's passed samples.
    pub runs: Vec<Vec<f64>>,
    /// The first round after start, apart from the warm runs (REQ-3978).
    pub first_round: Vec<f64>,
    pub outcomes: Tally,
}

/// One server on one project.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct ServerResult {
    pub server: String,
    /// False when the server couldn't import this project's build
    /// (REQ-3947).
    pub imported: bool,
    pub scenarios: Vec<ScenarioResult>,
}

/// One project's results across servers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct ProjectResult {
    pub project: String,
    pub servers: Vec<ServerResult>,
}

/// A whole server comparison.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct ComparisonRecord {
    pub label: String,
    pub conditions: Conditions,
    pub comparison: ComparisonConditions,
    pub servers: Vec<ServerConditions>,
    pub projects: Vec<ProjectResult>,
    /// Each server or project the run was asked for and couldn't measure,
    /// with the reason.
    pub skipped: Vec<String>,
}

impl ComparisonRecord {
    /// Write the record to `target/bench/<revision>-servers-<label>.json`.
    pub(crate) fn save(&self, root: &Path) -> Result<PathBuf> {
        let dir = root.join("target/bench");
        std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        let path = dir.join(format!(
            "{}-servers-{}.json",
            self.conditions.revision, self.label
        ));
        let json = serde_json::to_string_pretty(self).context("serializing the comparison")?;
        std::fs::write(&path, json).with_context(|| format!("writing {}", path.display()))?;
        Ok(path)
    }

    /// The printed report: the conditions, then per project one line per
    /// scenario and server.
    pub(crate) fn report(&self) -> String {
        let mut out = String::new();
        let c = &self.comparison;
        let _ = writeln!(out, "{}", self.conditions.describe());
        let _ = writeln!(
            out,
            "JDK {}, heap {}, {}, page cache {}, network {}, {} runs",
            c.jdk, c.heap, c.collector, c.page_cache, c.network, c.runs
        );
        let _ = writeln!(out, "positions: {}", c.position_rule);
        for server in &self.servers {
            let _ = writeln!(
                out,
                "server {} = {} {} (imports: {}; {})",
                server.id, server.name, server.version, server.import, server.persisted_state
            );
        }
        for skipped in &self.skipped {
            let _ = writeln!(out, "not measured: {skipped}");
        }
        for project in &self.projects {
            let _ = writeln!(out);
            let _ = writeln!(out, "{}", project.project);
            for line in project_lines(project) {
                let _ = writeln!(out, "  {line}");
            }
        }
        out
    }
}

/// One report line per scenario and server, scenarios in catalog order.
fn project_lines(project: &ProjectResult) -> Vec<String> {
    let mut by_scenario: BTreeMap<_, Vec<(&str, &ScenarioResult)>> = BTreeMap::new();
    for server in &project.servers {
        for scenario in &server.scenarios {
            by_scenario
                .entry((
                    catalog::order(&scenario.id),
                    scenario.id.as_str(),
                    scenario.figure.as_str(),
                ))
                .or_default()
                .push((server.server.as_str(), scenario));
        }
    }
    let mut lines = Vec::new();
    for ((_, id, figure), rows) in by_scenario {
        let events = rows
            .first()
            .map(|(_, s)| format!("{} -> {}", s.start, s.stop))
            .unwrap_or_default();
        lines.push(format!("{id} {figure} ({events})"));
        for (server, scenario) in rows {
            let imported = project
                .servers
                .iter()
                .find(|s| s.server == server)
                .is_some_and(|s| s.imported);
            let note = if imported {
                ""
            } else {
                " [build not imported]"
            };
            lines.push(format!(
                "    {server:<22} {}; {}{note}",
                summary(scenario),
                scenario.outcomes
            ));
        }
    }
    lines
}

/// A scenario's figure, as its kind reports it.
fn summary(scenario: &ScenarioResult) -> String {
    let show = |v: f64| format_value(v, scenario.unit);
    let first = Stats::of(&scenario.first_round)
        .map(|s| format!(", first round {}", show(s.min)))
        .unwrap_or_default();
    match scenario.kind {
        Kind::PerRequest => match Distribution::pooled(&scenario.runs) {
            Some(d) => format!(
                "p50 {} p95 {} p99 {} max {} (n={}){first}",
                show(d.p50),
                tail(d.p95, show),
                tail(d.p99, show),
                show(d.max),
                d.count
            ),
            None => format!("no passed samples{first}"),
        },
        Kind::PerRun => {
            let per_run: Vec<f64> = scenario.runs.iter().flatten().copied().collect();
            match Stats::of(&per_run) {
                Some(s) => format!("{} (spread {:.0}%){first}", show(s.min), s.spread() * 100.0),
                None => format!("no passed runs{first}"),
            }
        }
    }
}

fn tail(t: Tail, show: impl Fn(f64) -> String) -> String {
    match t {
        Tail::Estimate(v) => show(v),
        Tail::Max(v) => format!("max {}", show(v)),
    }
}

fn format_value(value: f64, unit: Unit) -> String {
    match unit {
        Unit::Seconds if value < 1.0 => format!("{:.1} ms", value * 1000.0),
        Unit::Seconds => format!("{value:.2} s"),
        Unit::Bytes => format!("{:.0} MB", value / 1_000_000.0),
        Unit::Count => format!("{value:.0}"),
        Unit::Percent => format!("{value:.1}%"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_bench_harness::outcome::Outcome;

    fn scenario(kind: Kind, runs: Vec<Vec<f64>>) -> ScenarioResult {
        let mut outcomes = Tally::default();
        for _ in runs.iter().flatten() {
            outcomes.add(Outcome::Passed);
        }
        outcomes.add(Outcome::Timeout);
        ScenarioResult {
            id: "E1".to_string(),
            figure: "completion after a dot".to_string(),
            start: "request first byte".to_string(),
            stop: "response first byte".to_string(),
            unit: Unit::Seconds,
            kind,
            runs,
            first_round: vec![0.2],
            outcomes,
        }
    }

    #[test]
    fn a_per_request_figure_reports_its_pooled_tail_with_the_sample_count() {
        let line = summary(&scenario(
            Kind::PerRequest,
            vec![vec![0.010, 0.020], vec![0.030]],
        ));
        assert_eq!(
            line,
            "p50 20.0 ms p95 max 30.0 ms p99 max 30.0 ms max 30.0 ms (n=3), first round 200.0 ms"
        );
    }

    #[test]
    fn a_per_run_figure_reports_its_minimum_and_spread() {
        let line = summary(&scenario(Kind::PerRun, vec![vec![2.0], vec![2.2]]));
        assert_eq!(line, "2.00 s (spread 10%), first round 200.0 ms");
    }

    #[test]
    fn a_saved_record_reads_back_unchanged() {
        let record = sample_record();
        let root = std::env::temp_dir().join(format!("vlie-servers-{}", std::process::id()));
        let path = record.save(&root).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        assert!(path.ends_with(format!("{}-servers-t.json", record.conditions.revision)));
        assert_eq!(
            serde_json::from_str::<ComparisonRecord>(&text).unwrap(),
            record
        );
    }

    #[test]
    fn the_report_names_both_events_and_flags_an_unimported_build() {
        let report = sample_record().report();
        assert!(
            report
                .contains("E1 completion after a dot (request first byte -> response first byte)")
        );
        assert!(report.contains("[build not imported]"));
        assert!(report.contains("not measured: jdtls: no installation"));
        assert!(report.contains("(imports: self; keeps nothing between sessions)"));
        assert!(report.contains("passed 1/2, timeout 1"));
    }

    /// `E10` sorts before `E2` as text, and the catalog lists it after.
    #[test]
    fn the_report_lists_scenarios_in_catalog_order() {
        let row = |id: &str, figure: &str| ScenarioResult {
            id: id.to_string(),
            figure: figure.to_string(),
            ..scenario(Kind::PerRun, vec![vec![1.0]])
        };
        let project = ProjectResult {
            project: "guava".to_string(),
            servers: vec![ServerResult {
                server: "vlie".to_string(),
                imported: true,
                scenarios: vec![
                    row("E10", "b"),
                    row("E2", "z"),
                    row("E2", "a"),
                    row("A1", "c"),
                ],
            }],
        };
        let lines = project_lines(&project);
        let titles: Vec<&str> = lines
            .iter()
            .filter(|l| !l.starts_with(' '))
            .filter_map(|l| l.split(" (").next())
            .collect();
        assert_eq!(titles, ["A1 c", "E2 a", "E2 z", "E10 b"]);
    }

    fn sample_record() -> ComparisonRecord {
        ComparisonRecord {
            label: "t".to_string(),
            conditions: Conditions::current("dist", None, true),
            comparison: ComparisonConditions {
                jdk: "Temurin 25".to_string(),
                heap: "8g".to_string(),
                collector: "-XX:+UseG1GC".to_string(),
                page_cache: "warmed".to_string(),
                network: "offline".to_string(),
                position_rule: "first, last, even".to_string(),
                runs: 2,
            },
            servers: vec![ServerConditions {
                id: "java-language-server".to_string(),
                name: "java-language-server".to_string(),
                version: "1".to_string(),
                settings: Value::Null,
                import: "self".to_string(),
                persisted_state: "keeps nothing between sessions".to_string(),
            }],
            skipped: vec!["jdtls: no installation".to_string()],
            projects: vec![ProjectResult {
                project: "guava".to_string(),
                servers: vec![ServerResult {
                    server: "java-language-server".to_string(),
                    imported: false,
                    scenarios: vec![scenario(Kind::PerRequest, vec![vec![0.01]])],
                }],
            }],
        }
    }
}
