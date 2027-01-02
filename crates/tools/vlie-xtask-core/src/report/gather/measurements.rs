// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Validates measurements collected from benchmark and first-use artifacts.

use anyhow::Result;

use super::super::inputs::{Budget, Conditions, Figure, PgoTimes, Project, Record, Unit};
use super::super::performance::Measured;
use super::super::schema::{Cause, Finding, Input, Measurement, PgoCompare, Section, Trial};
use super::Gathered;

/// The most seconds until the first correct diagnostic with filled caches
/// (`REQ-2043`).
const FIRST_USE_LIMIT: f64 = 60.0;
const FIRST_USE_PROJECTS: [&str; 3] = ["maven", "gradle", "android"];

impl Gathered {
    pub(super) fn add_record(
        &mut self,
        artifact: &str,
        section: Section,
        record: Record,
    ) -> Result<()> {
        for project in &record.projects {
            for figure in &project.figures {
                anyhow::ensure!(
                    figure.samples.iter().all(|sample| sample.is_finite()
                        && (figure.unit == Unit::Percent || *sample >= 0.0)),
                    "{} has an invalid sample",
                    figure.name
                );
                anyhow::ensure!(
                    figure.budget.is_none_or(|budget| budget.limit.is_finite()
                        && (figure.unit == Unit::Percent || budget.limit >= 0.0)),
                    "{} has an invalid budget",
                    figure.name
                );
            }
        }
        let measurement = Measurement {
            kind: record.kind.clone(),
            label: record.label.clone(),
            gated: record.gated,
            conditions: record.conditions.clone(),
            inputs: record
                .projects
                .iter()
                .map(|project| Input {
                    name: project.name.clone(),
                    language: project.language.clone(),
                    invalid_reason: project.invalid_reason.clone(),
                })
                .collect(),
        };
        let sections = &mut self.sections;
        match section {
            Section::Memory => sections.memory.push(measurement),
            Section::References => sections.references.push(measurement),
            Section::KotlinProbes => sections.kotlin_probes.push(measurement),
            _ => sections.lsp_budgets.push(measurement),
        }
        self.measured.push(Measured {
            artifact: artifact.to_owned(),
            section,
            is_compared: true,
            record,
        });
        Ok(())
    }

    /// The trials, and their budget as a record of the kind `first-use`. The
    /// trials don't say what machine they ran on, so no comparison uses them
    /// (`REQ-3920`). A trial that failed is a finding, and no budget judges it.
    pub(super) fn add_first_use(&mut self, trials: Vec<Trial>, checks_only: bool) {
        let mut measured = Vec::new();
        for project in FIRST_USE_PROJECTS {
            for cache in ["cold", "cached"] {
                let is_it = |trial: &&Trial| trial.project == project && trial.cache == cache;
                let mut matching = trials.iter().filter(is_it);
                let trial = matching.next();
                let duplicate = matching.next().is_some();
                let problem: &str = match trial {
                    None => "wasn't measured",
                    Some(_) if duplicate => "was measured more than once",
                    Some(Trial {
                        error: Some(error), ..
                    }) => &format!("failed: {error}"),
                    Some(trial) if checks_only && !ordered_first_use_events(trial) => {
                        "has missing or out-of-order first-use events"
                    }
                    Some(trial) if !checks_only && !ordered_first_use_times(trial) => {
                        "has missing or out-of-order first-use timings"
                    }
                    Some(trial) => {
                        if !checks_only && cache == "cached" {
                            measured.push(trial);
                        }
                        continue;
                    }
                };
                let message = format!("the {cache} first use of {project} {problem}");
                let finding = Finding::fail(Section::FirstUse, message);
                self.findings.push(finding.caused_by(Cause::Verdict));
            }
        }
        for trial in &trials {
            if !FIRST_USE_PROJECTS.contains(&trial.project.as_str())
                || !matches!(trial.cache.as_str(), "cold" | "cached")
            {
                let message = format!(
                    "unexpected first-use trial {} ({})",
                    trial.project, trial.cache
                );
                self.findings
                    .push(Finding::fail(Section::FirstUse, message).caused_by(Cause::Verdict));
            }
        }
        let projects: Vec<Project> = measured
            .into_iter()
            .map(|trial| Project {
                name: format!("{} ({})", trial.project, trial.cache),
                language: None,
                invalid_reason: None,
                figures: vec![Figure {
                    name: "first correct diagnostic".to_owned(),
                    unit: Unit::Seconds,
                    samples: trial.first_correct_semantic_s.into_iter().collect(),
                    budget: Some(Budget {
                        limit: FIRST_USE_LIMIT,
                        inclusive: true,
                    }),
                }],
            })
            .collect();
        if !projects.is_empty() {
            self.measured.push(Measured {
                artifact: "first-use-timings".to_owned(),
                section: Section::FirstUse,
                is_compared: false,
                record: Record {
                    kind: "first-use".to_owned(),
                    label: "first-use".to_owned(),
                    gated: true,
                    conditions: Conditions::default(),
                    projects,
                },
            });
        }
        self.sections.first_use = trials;
    }

    pub(super) fn add_pgo(&mut self, _file: &str, times: PgoTimes) -> Result<()> {
        anyhow::ensure!(times.baseline_ms > 0.0, "the baseline took no time");
        anyhow::ensure!(times.optimized_ms > 0.0, "the optimized build took no time");
        anyhow::ensure!(times.runs > 0, "the comparison has no runs");
        let ratio = times.optimized_ms / times.baseline_ms;
        anyhow::ensure!(ratio.is_finite(), "comparison ratio overflow");
        if ratio >= 1.0 {
            let message = format!(
                "the build with {} for {} takes {ratio:.3} of the plain one's time",
                times.passes.join(" and "),
                times.platform
            );
            self.findings
                .push(Finding::warn(Section::PgoCompare, message));
        }
        self.sections.pgo_compare.push(PgoCompare {
            platform: times.platform,
            passes: times.passes,
            runs: times.runs,
            baseline_ms: times.baseline_ms,
            optimized_ms: times.optimized_ms,
            ratio,
        });
        Ok(())
    }
}

fn ordered_first_use_events(trial: &Trial) -> bool {
    let (Some(accepted), Some(started), Some(syntax), Some(ended), Some(semantic)) = (
        trial.sync_accept_event,
        trial.sync_start_event,
        trial.first_syntax_event,
        trial.sync_end_event,
        trial.first_correct_semantic_event,
    ) else {
        return false;
    };
    trial.checks_only
        && trial.installed == Some(true)
        && trial.trusted == Some(true)
        && accepted > 0
        && accepted < started
        && started < ended
        && syntax > 0
        && syntax != accepted
        && syntax != started
        && syntax < ended
        && ended < semantic
}

fn ordered_first_use_times(trial: &Trial) -> bool {
    let (Some(installed), Some(syntax), Some(ended)) =
        (trial.install_s, trial.first_syntax_s, trial.sync_end_s)
    else {
        return false;
    };
    !trial.checks_only
        && installed >= 0.0
        && installed <= syntax
        && syntax < ended
        && trial
            .first_correct_semantic_s
            .map_or(trial.cache == "cached", |semantic| ended < semantic)
}
