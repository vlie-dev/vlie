// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask bench flow`: how long each flow pass takes on one function
//! body (REQ-2727, REQ-2728, REQ-2729, REQ-2730).
//!
//! `vlie check` times the whole flow phase, which hides a slow pass behind a
//! fast one and a slow body behind a fast one. This loads each probe project
//! in process, prepares the flow inputs of every function body flow analysis
//! checks untimed (a declaration with no body is not one), and times four
//! passes over each body: building the control-flow graph, definite
//! assignment, liveness and reachability. What a typical body is isn't
//! settled, so each pass reports the median, the 95th and 99th percentile and
//! the slowest body beside its budget. The budgets are targets: the figures
//! are reported against them, and nothing gates on them.

use std::io::Write as _;
use std::time::Instant;

use std::fmt::Write as _;

use anyhow::{Context, Result, bail};
use clap::Args;
use vlie_cfg_queries::FlowBody;

use super::probe::{self, Selected};
use vlie_bench_harness::record::{Conditions, Figure, ProjectRecord, Record, Unit};
use vlie_bench_interactive::lsp::percentile;

/// A flow pass and its per-body budget, in seconds.
pub struct Pass {
    pub name: &'static str,
    pub budget: f64,
    pub requirement: &'static str,
}

pub const PASSES: [Pass; 4] = [
    Pass {
        name: "cfg",
        budget: 0.001,
        requirement: "REQ-2727",
    },
    Pass {
        name: "definite-assignment",
        budget: 0.0005,
        requirement: "REQ-2728",
    },
    Pass {
        name: "liveness",
        budget: 0.0005,
        requirement: "REQ-2729",
    },
    Pass {
        name: "reachability",
        budget: 0.0001,
        requirement: "REQ-2730",
    },
];

/// The body percentiles each run reports.
pub const PERCENTILES: [(&str, f64); 4] =
    [("p50", 0.50), ("p95", 0.95), ("p99", 0.99), ("max", 1.0)];

#[derive(Args)]
pub struct FlowArgs {
    /// Measure one corpus project, by name, instead of the probe set.
    #[arg(long)]
    pub project: Option<String>,
    /// Timed passes over every body; the minimum of each percentile is
    /// reported, with its spread.
    #[arg(long, default_value_t = 5)]
    pub runs: usize,
    /// Analysis workers while the project loads.
    #[arg(long)]
    pub jobs: Option<usize>,
    /// The name the results are saved under in `target/bench/`.
    #[arg(long)]
    pub label: Option<String>,
}

pub(crate) fn run(args: FlowArgs) -> Result<()> {
    if args.runs == 0 {
        bail!("--runs must be at least 1");
    }
    let root = probe::workspace_root()?;
    let profile = probe::own_profile();
    if profile != "dist" {
        writeln!(
            std::io::stderr(),
            "warning: measuring the `{profile}` build; for a quotable figure run \
             `cargo xtask bench flow` from a `--profile dist` build"
        )
        .expect("failed printing to stderr");
    }
    let selected = probe::select(&root, args.project.as_deref())?;
    let conditions = Conditions::current(&profile, args.jobs, false);
    let mut projects = Vec::new();
    for project in &selected {
        writeln!(
            std::io::stderr(),
            "timing flow passes on {} ({} runs)...",
            project.name,
            args.runs
        )
        .expect("failed printing to stderr");
        projects.push(ProjectRecord {
            language: project.language,
            invalid_reason: None,
            name: project.name.clone(),
            figures: measure_on_analysis_stack(project, &args)?,
        });
    }
    let record = Record {
        kind: "flow".to_string(),
        label: args.label.unwrap_or_else(|| "flow".to_string()),
        gated: false,
        conditions,
        projects,
    };
    report(&record);
    let path = record.save(&root)?;
    writeln!(std::io::stdout()).expect("failed printing to stdout");
    writeln!(std::io::stdout(), "saved {}", path.display()).expect("failed printing to stdout");
    Ok(())
}

/// Run [`measure`] with the analysis thread stack size, which the shared
/// recursion budget for parsing and HIR lowering assumes.
pub fn measure_on_analysis_stack(project: &Selected, args: &FlowArgs) -> Result<Vec<Figure>> {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("bench-flow".to_string())
            .stack_size(vlie_runtime::depth::stack_size())
            .spawn_scoped(scope, || measure(project, args))
            .context("starting the measuring thread")?
            .join()
            .map_err(|_| anyhow::anyhow!("the measuring thread panicked"))?
    })
}

/// One run's per-body latency of each pass, in seconds, indexed like
/// [`PASSES`].
type RunSamples = [Vec<f64>; 4];

/// Every body of `project`, timed `args.runs` times, as one figure per pass
/// and percentile with one sample per run, plus the body count.
pub fn measure(project: &Selected, args: &FlowArgs) -> Result<Vec<Figure>> {
    let session = vlied_check::Session::open(&project.dir, None, args.jobs, |warning| {
        writeln!(std::io::stderr(), "warning: {warning}").expect("failed printing to stderr");
    })
    .with_context(|| format!("loading {}", project.dir.display()))?;
    let db = session.database();
    let mut functions = Vec::new();
    for &file in session.files() {
        let Some(source) = vlie_salsa::Db::lookup_file(db, file) else {
            continue;
        };
        functions.extend(vlie_hir_queries::file_functions(db, source));
        functions.extend(vlie_hir_queries::file_field_initializers(db, source));
    }
    let bodies: Vec<FlowBody<'_>> = functions
        .into_iter()
        .filter_map(|func| FlowBody::prepare(db, func))
        .collect();
    if bodies.is_empty() {
        bail!("{} has no function body to time", project.name);
    }

    let runs: Vec<RunSamples> = (0..args.runs).map(|_| time_bodies(&bodies)).collect();
    let mut figures = vec![Figure::new(
        "bodies",
        Unit::Count,
        vec![bodies.len() as f64],
    )];
    for (index, pass) in PASSES.iter().enumerate() {
        for (label, quantile) in PERCENTILES {
            let samples = runs
                .iter()
                .map(|run| percentile(&run[index], quantile))
                .collect();
            figures.push(Figure::new(
                format!("{}:{label}", pass.name),
                Unit::Seconds,
                samples,
            ));
        }
    }
    Ok(figures)
}

/// The latency of each pass on every body, once.
fn time_bodies(bodies: &[FlowBody<'_>]) -> RunSamples {
    let mut samples: RunSamples = std::array::from_fn(|_| Vec::with_capacity(bodies.len()));
    for body in bodies {
        let started = Instant::now();
        let graph = std::hint::black_box(body.graph());
        samples[0].push(started.elapsed().as_secs_f64());

        let started = Instant::now();
        std::hint::black_box(body.definite_assignment(std::hint::black_box(&graph)));
        samples[1].push(started.elapsed().as_secs_f64());

        let started = Instant::now();
        std::hint::black_box(body.liveness(std::hint::black_box(&graph)));
        samples[2].push(started.elapsed().as_secs_f64());

        let started = Instant::now();
        std::hint::black_box(body.reachability(std::hint::black_box(&graph)));
        samples[3].push(started.elapsed().as_secs_f64());
    }
    samples
}

fn report(record: &Record) {
    writeln!(std::io::stdout(), "{}", record.conditions.describe())
        .expect("failed printing to stdout");
    for project in &record.projects {
        writeln!(std::io::stdout()).expect("failed printing to stdout");
        let bodies = project
            .figure("bodies")
            .and_then(Figure::stats)
            .map_or(0.0, |stats| stats.min);
        writeln!(std::io::stdout(), "{} ({bodies:.0} bodies)", project.name)
            .expect("failed printing to stdout");
        writeln!(
            std::io::stdout(),
            "  {:<20} {:>9} {:>9} {:>9} {:>9}  {:>9}",
            "pass",
            "p50",
            "p95",
            "p99",
            "max",
            "budget"
        )
        .expect("failed printing to stdout");
        for pass in &PASSES {
            let mut line = format!("  {:<20}", pass.name);
            let mut worst_spread = 0.0_f64;
            for (label, _) in PERCENTILES {
                let stats = project
                    .figure(&format!("{}:{label}", pass.name))
                    .and_then(Figure::stats);
                match stats {
                    Some(stats) => {
                        let _ = write!(line, " {:>6.1} µs", stats.min * 1e6);
                        worst_spread = worst_spread.max(stats.spread());
                    }
                    None => {
                        let _ = write!(line, " {:>9}", "-");
                    }
                }
            }
            let _ = write!(
                line,
                "  < {:>4.0} µs  (spread {:.0}%)",
                pass.budget * 1e6,
                worst_spread * 100.0
            );
            writeln!(std::io::stdout(), "{line}").expect("failed printing to stdout");
        }
    }
    writeln!(std::io::stdout()).expect("failed printing to stdout");
    writeln!(
        std::io::stdout(),
        "budgets: {} — targets measured locally; nothing gates on them",
        PASSES
            .iter()
            .map(|pass| format!("{} {}", pass.name, pass.requirement))
            .collect::<Vec<_>>()
            .join(", ")
    )
    .expect("failed printing to stdout");
}
