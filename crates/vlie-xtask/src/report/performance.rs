// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The figures of a run against their budgets and against the previous snapshot.
//!
//! A gated record's missed budget fails the run. A violation of a limit of zero
//! and a budgeted figure without a value fail it whether the record is gated or
//! not: a count has no noise, and a benchmark names a budget only for what it
//! measures. Another miss of a record that isn't gated, little headroom, and a
//! rise past the noise are warnings.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::inputs::{Conditions, Figure, Project, Record, Unit};
use super::schema::{
    Cause, Change, FigureReport, Finding, Performance, Pipeline, Run, SCHEMA_VERSION, Section,
    Status,
};

/// The least noise that a comparison assumes (`REQ-3918`).
const NOISE_FLOOR: f64 = 0.05;
/// The rise that a warning reports (`REQ-3919`).
const DRIFT: f64 = 0.10;
/// The headroom under which a warning reports a budget.
const HEADROOM_PERCENT: f64 = 20.0;

/// `perf-snapshot.json`, version 1: the figures that the next run compares its
/// own with.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Snapshot {
    pub(super) schema_version: u32,
    pub(super) pipeline: Pipeline,
    pub(super) run: Run,
    pub(super) records: Vec<SnapshotRecord>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct SnapshotRecord {
    pub(super) kind: String,
    pub(super) label: String,
    pub(super) conditions: Conditions,
    pub(super) figures: Vec<SnapshotFigure>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct SnapshotFigure {
    pub(super) input: String,
    pub(super) name: String,
    pub(super) unit: Unit,
    pub(super) value: f64,
    pub(super) spread: f64,
    pub(super) limit: Option<f64>,
}

/// A record, the artifact that has it, and the section it belongs to.
#[derive(Debug)]
pub(super) struct Measured {
    pub(super) artifact: String,
    pub(super) section: Section,
    /// Whether the record says what it was measured under, so that a record of
    /// another run can compare with it.
    pub(super) is_compared: bool,
    pub(super) record: Record,
}

/// The least and the most of the runs.
#[derive(Clone, Copy)]
struct Stats {
    min: f64,
    max: f64,
}

impl Stats {
    fn of(samples: &[f64]) -> Option<Self> {
        let mut values = samples.iter().copied().filter(|value| value.is_finite());
        let first = values.next()?;
        let (min, max) = values.fold((first, first), |(min, max), value| {
            (min.min(value), max.max(value))
        });
        Some(Self { min, max })
    }

    /// The slowest run over the fastest, less 1.
    fn spread(self) -> f64 {
        if self.min <= 0.0 {
            return 0.0;
        }
        (self.max - self.min) / self.min
    }

    /// The value that a budget judges. A count has no noise.
    fn judged(self, unit: Unit) -> f64 {
        match unit {
            Unit::Count => self.max,
            Unit::Seconds | Unit::Bytes | Unit::Percent => self.min,
        }
    }
}

/// Judges every record, and compares it with `previous`.
pub(super) fn judge(
    measured: &[Measured],
    previous: Option<&Snapshot>,
) -> (Performance, Vec<Finding>) {
    let mut performance = Performance {
        previous: previous.map(|snapshot| snapshot.run.clone()),
        ..Performance::default()
    };
    let mut findings = Vec::new();
    for Measured {
        section,
        is_compared,
        record,
        ..
    } in measured
    {
        if record.projects.is_empty() {
            let message = format!("{} measured nothing", record.label);
            findings.push(Finding::fail(*section, message).caused_by(Cause::Verdict));
        }
        for project in &record.projects {
            if let Some(reason) = &project.invalid_reason {
                let message = format!("{} wasn't measured: {reason}", project.name);
                findings.push(Finding::fail(*section, message).caused_by(Cause::Verdict));
            }
            let watched: Vec<&Figure> = project
                .figures
                .iter()
                .filter(|figure| figure.budget.is_some() || is_watched(&record.kind, &figure.name))
                .collect();
            if watched.is_empty() {
                continue;
            }
            let base = previous.filter(|_| *is_compared).and_then(|previous| {
                let (base, note) = find_base(previous, record, project);
                performance.notes.extend(note);
                base
            });
            for figure in watched {
                let report = report_figure(*section, record, project, figure, base.as_ref());
                findings.extend(find_problems(&report, base.as_ref()));
                performance.figures.push(report);
            }
        }
    }
    findings.extend(previous.and_then(|previous| find_vanished(previous, measured)));
    (performance, findings)
}

/// Whether a change of a figure without a budget is reported: a whole check
/// (`REQ-3919`), and the slow keystrokes, because the budget judges the fastest.
fn is_watched(kind: &str, figure: &str) -> bool {
    match kind {
        "check" => matches!(figure, "total" | "peak_rss"),
        "keystroke" => figure.ends_with(": p95 keystroke reparse"),
        _ => false,
    }
}

/// The previous record that a project compares with.
struct Base<'a> {
    record: &'a SnapshotRecord,
    /// The change of the processor between both, if any.
    processor: Option<String>,
}

/// The record of `previous` that measured `project` under the conditions of
/// `record`, and a note that says why there is none or that the processor
/// changed.
fn find_base<'a>(
    previous: &'a Snapshot,
    record: &Record,
    project: &Project,
) -> (Option<Base<'a>>, Option<String>) {
    let subject = format!("{} ({})", project.name, record.label);
    let mut refusal = None;
    for candidate in &previous.records {
        let has_input = |figure: &SnapshotFigure| figure.input == project.name;
        if candidate.kind != record.kind || !candidate.figures.iter().any(has_input) {
            continue;
        }
        let Some(reason) = find_difference(&candidate.conditions, &record.conditions) else {
            let processor = processor_change(&candidate.conditions, &record.conditions);
            let note = processor
                .as_ref()
                .map(|change| format!("{subject}: {change}"));
            let base = Base {
                record: candidate,
                processor,
            };
            return (Some(base), note);
        };
        refusal.get_or_insert(reason);
    }
    let reason = refusal.unwrap_or_else(|| "the previous snapshot lacks it".to_owned());
    (None, Some(format!("{subject} isn't compared: {reason}")))
}

/// Why figures measured under `old` and `new` don't compare. Machines of one
/// runner class compare whatever processor each has, because the class hands
/// out several.
fn find_difference(old: &Conditions, new: &Conditions) -> Option<String> {
    if old.machine.is_none() || new.machine.is_none() {
        return Some("a record doesn't name its machine".to_owned());
    }
    let mut conditions = vec![
        ("runner class", &old.runner_class, &new.runner_class),
        ("machine", &old.machine, &new.machine),
        ("build profile", &old.profile, &new.profile),
        ("worker count", &old.jobs, &new.jobs),
        ("stub cache", &old.cache, &new.cache),
    ];
    if old.runner_class.is_none() {
        conditions.push(("CPU model", &old.cpu_model, &new.cpu_model));
    }
    let (name, old, new) = conditions.into_iter().find(|(_, old, new)| old != new)?;
    let show = |value: &Option<String>| value.clone().unwrap_or_else(|| "unknown".to_owned());
    Some(format!("the {name} was {} and is {}", show(old), show(new)))
}

fn processor_change(old: &Conditions, new: &Conditions) -> Option<String> {
    let name = |conditions: &Conditions| {
        let model = conditions.cpu_model.as_deref();
        model.unwrap_or("unknown").to_owned()
    };
    let (old, new) = (name(old), name(new));
    (old != new).then(|| format!("the CPU model changed from {old} to {new}"))
}

fn report_figure(
    section: Section,
    record: &Record,
    project: &Project,
    figure: &Figure,
    base: Option<&Base<'_>>,
) -> FigureReport {
    let stats = Stats::of(&figure.samples);
    let value = stats.map(|stats| stats.judged(figure.unit));
    let headroom_percent = figure
        .budget
        .filter(|budget| budget.limit > 0.0)
        .zip(value)
        .map(|(budget, value)| 100.0 * (budget.limit - value) / budget.limit);
    let change = base.zip(stats).and_then(|(base, stats)| {
        let same = |old: &&SnapshotFigure| {
            old.input == project.name && old.name == figure.name && old.unit == figure.unit
        };
        compare(base.record.figures.iter().find(same)?, stats)
    });
    let met = figure.budget.is_none_or(|budget| {
        value.is_some_and(|value| {
            if budget.inclusive {
                value <= budget.limit
            } else {
                value < budget.limit
            }
        })
    });
    let drifted = change
        .as_ref()
        .is_some_and(|change| change.regression && change.delta_percent > DRIFT * 100.0);
    let is_strict = record.gated || is_zero(figure.budget.map(|budget| budget.limit));
    let status = if !met && (value.is_none() || is_strict) {
        Status::Fail
    } else if !met || drifted || is_tight(headroom_percent) {
        Status::Warn
    } else {
        Status::Pass
    };
    FigureReport {
        section,
        record: record.label.clone(),
        input: project.name.clone(),
        name: figure.name.clone(),
        unit: figure.unit,
        gated: record.gated,
        value,
        runs: figure.samples.len(),
        spread_percent: stats.map(|stats| 100.0 * stats.spread()),
        limit: figure.budget.map(|budget| budget.limit),
        limit_inclusive: figure.budget.map(|budget| budget.inclusive),
        headroom_percent,
        met,
        change,
        status,
    }
}

/// Whether the limit allows nothing, such as no failed request.
fn is_zero(limit: Option<f64>) -> bool {
    limit.is_some_and(|limit| limit == 0.0)
}

fn is_tight(headroom_percent: Option<f64>) -> bool {
    headroom_percent.is_some_and(|headroom| headroom < HEADROOM_PERCENT)
}

/// The change of a time or an amount of memory, by the minimum of the runs. A
/// rise is a regression when it is more than the noise of either run
/// (`REQ-3918`).
fn compare(old: &SnapshotFigure, new: Stats) -> Option<Change> {
    if !matches!(old.unit, Unit::Seconds | Unit::Bytes) || old.value <= 0.0 {
        return None;
    }
    let threshold = NOISE_FLOOR.max(old.spread).max(new.spread());
    Some(Change {
        previous: old.value,
        delta_percent: 100.0 * (new.min - old.value) / old.value,
        threshold_percent: 100.0 * threshold,
        regression: new.min > old.value * (1.0 + threshold),
    })
}

/// What to report of one figure: a missed budget or little headroom, and a
/// drift.
fn find_problems(figure: &FigureReport, base: Option<&Base<'_>>) -> Vec<Finding> {
    let subject = format!("{}, {}", figure.input, figure.name);
    let show = |value: f64| show_value(figure.unit, value);
    let mut problems = Vec::new();
    match (figure.value, figure.limit) {
        (None, Some(_)) => {
            let message = format!("{subject}: the budgeted figure is missing");
            problems.push(Finding::fail(figure.section, message).caused_by(Cause::Verdict));
        }
        (Some(value), Some(_)) if !figure.met => {
            let message = if is_zero(figure.limit) {
                format!("{subject}: {}, and the limit is zero", show(value))
            } else {
                let limit = show_limit(figure).unwrap_or_default();
                format!("{subject}: {} misses the budget of {limit}", show(value))
            };
            // The status of a missed budget is how severe the miss is.
            let finding = Finding::new(figure.status, figure.section, message);
            problems.push(finding.caused_by(Cause::Verdict));
        }
        (Some(value), Some(limit)) if is_tight(figure.headroom_percent) => {
            let headroom = figure.headroom_percent.unwrap_or_default();
            let message = format!(
                "{subject}: {} leaves {headroom:.1} % of the budget of {}",
                show(value),
                show(limit)
            );
            problems.push(Finding::warn(figure.section, message));
        }
        _ => {}
    }
    if let Some((change, value)) = figure.change.as_ref().zip(figure.value)
        && change.regression
        && change.delta_percent > DRIFT * 100.0
    {
        let mut message = format!(
            "{subject}: rose by {:.1} %, from {} to {}, with a noise of {:.1} %",
            change.delta_percent,
            show(change.previous),
            show(value),
            change.threshold_percent
        );
        if let Some(processor) = base.and_then(|base| base.processor.as_ref()) {
            message.push_str("; ");
            message.push_str(processor);
        }
        problems.push(Finding::warn(figure.section, message));
    }
    problems
}

/// The budgeted figures of `previous` that this run no longer has, among the
/// kinds of records that it has and compares.
fn find_vanished(previous: &Snapshot, measured: &[Measured]) -> Option<Finding> {
    let kinds: BTreeSet<&str> = measured
        .iter()
        .filter(|measured| measured.is_compared)
        .map(|measured| measured.record.kind.as_str())
        .collect();
    let figures: BTreeSet<(&str, &str, &str)> = measured
        .iter()
        .flat_map(|measured| {
            let record = &measured.record;
            record.projects.iter().flat_map(move |project| {
                project.figures.iter().map(move |figure| {
                    (
                        record.kind.as_str(),
                        project.name.as_str(),
                        figure.name.as_str(),
                    )
                })
            })
        })
        .collect();
    let vanished: Vec<String> = previous
        .records
        .iter()
        .filter(|record| kinds.contains(record.kind.as_str()))
        .flat_map(|record| record.figures.iter().map(move |figure| (record, figure)))
        .filter(|(record, figure)| {
            let key = (
                record.kind.as_str(),
                figure.input.as_str(),
                figure.name.as_str(),
            );
            figure.limit.is_some() && !figures.contains(&key)
        })
        .map(|(_, figure)| format!("{}, {}", figure.input, figure.name))
        .collect();
    (!vanished.is_empty()).then(|| {
        let message = format!(
            "the previous snapshot has figures that this run lacks: {}",
            vanished.join("; ")
        );
        Finding::warn(Section::Performance, message)
    })
}

/// The snapshot of the figures that have a value. A run without one has a
/// snapshot without records, so whoever needs the file finds it.
pub(super) fn snapshot(pipeline: Pipeline, run: &Run, measured: &[Measured]) -> Snapshot {
    let records = measured
        .iter()
        .map(|Measured { record, .. }| SnapshotRecord {
            kind: record.kind.clone(),
            label: record.label.clone(),
            conditions: record.conditions.clone(),
            figures: record
                .projects
                .iter()
                .flat_map(|project| {
                    project
                        .figures
                        .iter()
                        .filter_map(|figure| snapshot_figure(&record.kind, project, figure))
                })
                .collect(),
        })
        .filter(|record| !record.figures.is_empty())
        .collect();
    Snapshot {
        schema_version: SCHEMA_VERSION,
        pipeline,
        run: run.clone(),
        records,
    }
}

fn snapshot_figure(kind: &str, project: &Project, figure: &Figure) -> Option<SnapshotFigure> {
    if figure.budget.is_none() && !is_watched(kind, &figure.name) {
        return None;
    }
    let stats = Stats::of(&figure.samples)?;
    Some(SnapshotFigure {
        input: project.name.clone(),
        name: figure.name.clone(),
        unit: figure.unit,
        value: stats.judged(figure.unit),
        spread: stats.spread(),
        limit: figure.budget.map(|budget| budget.limit),
    })
}

/// The limit of a figure for a reader, with a `<` when a value has to be under
/// it.
pub(super) fn show_limit(figure: &FigureReport) -> Option<String> {
    let limit = show_value(figure.unit, figure.limit?);
    Some(if figure.limit_inclusive == Some(false) {
        format!("< {limit}")
    } else {
        limit
    })
}

/// `value` for a reader: times in milliseconds under a second.
pub(super) fn show_value(unit: Unit, value: f64) -> String {
    match unit {
        Unit::Seconds if value.abs() < 1.0 => format!("{:.2} ms", value * 1000.0),
        Unit::Seconds => format!("{value:.2} s"),
        Unit::Bytes => format!("{:.1} MB", value / 1_000_000.0),
        Unit::Count => format!("{value:.0}"),
        Unit::Percent => format!("{value:.1} %"),
    }
}
