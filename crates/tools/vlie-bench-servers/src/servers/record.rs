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
pub struct ComparisonConditions {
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
pub struct ServerConditions {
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
pub enum Kind {
    /// Many samples per run, pooled into a distribution (REQ-3948).
    PerRequest,
    /// One value per run, reported as the minimum with its spread
    /// (REQ-3950).
    PerRun,
}

/// One scenario's results for one server on one project.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScenarioResult {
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
pub struct ServerResult {
    pub server: String,
    /// False when the server couldn't import this project's build
    /// (REQ-3947).
    pub imported: bool,
    pub scenarios: Vec<ScenarioResult>,
}

/// One project's results across servers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectResult {
    pub project: String,
    pub servers: Vec<ServerResult>,
}

/// A whole server comparison.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ComparisonRecord {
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
    pub fn save(&self, root: &Path) -> Result<PathBuf> {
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
    pub fn report(&self) -> String {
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
pub fn project_lines(project: &ProjectResult) -> Vec<String> {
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
pub fn summary(scenario: &ScenarioResult) -> String {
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
