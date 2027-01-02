// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask bench infer`: how long type inference takes on one function
//! body (REQ-3901).
//!
//! `vlie check` times whole-project analysis, which averages slow inference
//! paths into parsing, resolution, stub decoding and flow. This loads each
//! probe project once in process via `vlied_check::Session::open`, forces workspace
//! prerequisites (`item_tree` and `vlie_analysis::warm_shared_queries`), and
//! collects every Java and Kotlin function and field initializer that has a
//! body (declarations without a body, such as abstract methods, bodiless
//! interface methods and fields without initializers, are excluded).
//!
//! Why `vlie_inference_bodies::inference_uncached` on a warmed database instead of a
//! revision bump or a fresh database per run:
//!
//! - A revision bump without mutating inputs leaves every memo valid through
//!   Salsa's durability and early-cutoff validation, so `vlie_inference_bodies::inference`
//!   returns a memo hit instead of running.
//! - Even a fresh database per run lets an earlier body populate
//!   `inference_cyclic` (which has no LRU) for a later sampled body in the
//!   same run — for example a Kotlin caller reading an omitted-return callee,
//!   a mutually recursive cycle, an inferred property, or a Java body with an
//!   anonymous class — turning that later sample into a memo hit.
//! - Warming only source-declared types misses library types referenced solely
//!   inside method bodies (e.g. `new java.util.ArrayList<String>()`) and
//!   supertype edges reachable past an incomplete hierarchy.
//!
//! Before timing each body, `vlie_inference_bodies::inference(db, func)`,
//! `vlie_name_resolution::file_import_map(db, source)` and
//! `vlie_hir_queries::function_body(db, func)` run untimed so every prerequisite that
//! body actually reads (item trees, declaration index, body-only classpath
//! stubs, supertype hierarchies in every class view, implicit return types of
//! callees, and LRU-bounded queries) is warm in `db`. The timed call then
//! invokes `vlie_inference_bodies::inference_uncached(db, func)`, which runs the full
//! per-body inference pass without reading or storing `func`'s own Salsa
//! inference memo.
//!
//! A typical function is defined as the median (`p50`) body, and the report
//! prints `p50`, `p95`, `p99` and `max` beside the 1 ms target (`BUDGET =
//! 0.001`). The budget is a target: figures are reported against it and
//! nothing gates on them.

use std::fmt::Write as _;
use std::io::Write as _;
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use clap::Args;
use vlie_core::Language;
use vlie_hir_queries::{FunctionLoc, InferenceResult};
use vlie_salsa::{Db, SourceFile, VlieDatabase};

use super::probe::{self, Selected};
use vlie_bench_harness::record::{Conditions, Figure, ProjectRecord, Record, Unit};
use vlie_bench_interactive::lsp::percentile;

/// Per-function type inference target, in seconds (REQ-3901: under 1 ms).
pub const BUDGET: f64 = 0.001;

/// The body percentiles each run reports.
pub const PERCENTILES: [(&str, f64); 4] =
    [("p50", 0.50), ("p95", 0.95), ("p99", 0.99), ("max", 1.0)];

#[derive(Args)]
pub struct InferArgs {
    /// Measure one corpus project, by name, instead of the probe set.
    #[arg(long)]
    pub project: Option<String>,
    /// Timed cold passes over every body; the minimum of each percentile is
    /// reported, with its spread.
    #[arg(long, default_value_t = 3)]
    pub runs: usize,
    /// Analysis workers while the project loads.
    #[arg(long)]
    pub jobs: Option<usize>,
    /// The name the results are saved under in `target/bench/`.
    #[arg(long)]
    pub label: Option<String>,
}

pub(crate) fn run(args: &InferArgs) -> Result<()> {
    if args.runs == 0 {
        bail!("--runs must be at least 1");
    }
    let root = probe::workspace_root()?;
    let profile = probe::own_profile();
    if profile != "dist" {
        writeln!(
            std::io::stderr(),
            "warning: measuring the `{profile}` build; for a quotable figure run \
             `cargo xtask bench infer` from a `--profile dist` build"
        )
        .expect("failed printing to stderr");
    }
    let selected = probe::select(&root, args.project.as_deref())?;
    let conditions = Conditions::current(&profile, args.jobs, false);
    let record = build_record(&selected, args, conditions)?;
    write!(std::io::stdout(), "{}", render_report(&record)).expect("failed printing to stdout");
    let path = record.save(&root)?;
    writeln!(std::io::stdout()).expect("failed printing to stdout");
    writeln!(std::io::stdout(), "saved {}", path.display()).expect("failed printing to stdout");
    Ok(())
}

/// Measure every selected project and assemble its [`Record`].
pub fn build_record(
    selected: &[Selected],
    args: &InferArgs,
    conditions: Conditions,
) -> Result<Record> {
    let mut projects = Vec::new();
    for project in selected {
        writeln!(
            std::io::stderr(),
            "timing type inference on {} ({} runs)...",
            project.name,
            args.runs
        )
        .expect("failed printing to stderr");
        projects.push(ProjectRecord {
            language: project.language,
            invalid_reason: None,
            name: project.name.clone(),
            figures: measure_on_analysis_stack(project, args)?,
        });
    }
    Ok(Record {
        kind: "infer".to_string(),
        label: args.label.clone().unwrap_or_else(|| "infer".to_string()),
        gated: false,
        conditions,
        projects,
    })
}

/// Run `measure` with the analysis thread stack size, which the shared
/// recursion budget for parsing, HIR lowering and inference assumes.
pub fn measure_on_analysis_stack(project: &Selected, args: &InferArgs) -> Result<Vec<Figure>> {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("bench-infer".to_string())
            .stack_size(vlie_runtime::depth::stack_size())
            .spawn_scoped(scope, || measure(project, args))
            .context("starting the measuring thread")?
            .join()
            .map_err(|_| anyhow::anyhow!("the measuring thread panicked"))?
    })
}

/// Every function body of `project`, timed cold `args.runs` times, as one
/// figure per percentile with one sample per run, plus the body count.
fn measure(project: &Selected, args: &InferArgs) -> Result<Vec<Figure>> {
    let session = vlied_check::Session::open(&project.dir, None, args.jobs, |warning| {
        writeln!(std::io::stderr(), "warning: {warning}").expect("failed printing to stderr");
    })
    .with_context(|| format!("loading {}", project.dir.display()))?;

    measure_database(
        session.database(),
        session.files(),
        &project.name,
        args.runs,
    )
}

/// Measure every function body in `db` for `runs` cold passes.
fn measure_database(
    db: &VlieDatabase,
    files: &[vlie_core::FileId],
    project_name: &str,
    runs: usize,
) -> Result<Vec<Figure>> {
    let bodies = collect_bodies(db, files);
    if bodies.is_empty() {
        bail!("{project_name} has no function body to time");
    }

    let mut run_samples = Vec::with_capacity(runs);
    for _ in 0..runs {
        run_samples.push(
            time_bodies(db, &bodies)
                .map(|sample| sample.seconds)
                .collect::<Vec<_>>(),
        );
    }

    Ok(body_figures(bodies.len(), &run_samples))
}

/// The body count, then one figure per percentile with one sample per run.
pub fn body_figures(bodies: usize, run_samples: &[Vec<f64>]) -> Vec<Figure> {
    let mut figures = vec![Figure::new("bodies", Unit::Count, vec![bodies as f64])];
    for (label, quantile) in PERCENTILES {
        let samples = run_samples
            .iter()
            .map(|run| percentile(run, quantile))
            .collect();
        figures.push(Figure::new(
            format!("infer:{label}"),
            Unit::Seconds,
            samples,
        ));
    }
    figures
}

/// Force workspace-wide item trees and shared queries untimed, then collect
/// every Java or Kotlin function and field initializer that has a body.
pub fn collect_bodies<'db>(
    db: &'db VlieDatabase,
    files: &[vlie_core::FileId],
) -> Vec<(SourceFile, FunctionLoc<'db>)> {
    let mut sources = Vec::with_capacity(files.len());
    for &file in files {
        let Some(source) = Db::lookup_file(db, file) else {
            continue;
        };
        if !matches!(
            source.language(db),
            Language::Java | Language::Kotlin | Language::KotlinScript
        ) {
            continue;
        }
        vlie_item_tree::queries::item_tree(db, source);
        sources.push(source);
    }

    vlie_analysis::warm_shared_queries(db);

    let mut bodies = Vec::new();
    for source in sources {
        let functions = vlie_hir_queries::file_functions(db, source);
        let initializers = vlie_hir_queries::file_field_initializers(db, source);
        for func in functions.into_iter().chain(initializers) {
            if vlie_hir_queries::function_body(db, func)
                .body
                .body_expr
                .is_some()
            {
                bodies.push((source, func));
            }
        }
    }
    bodies
}

/// One cold per-body inference measurement with its two results.
pub struct BodySample<'db> {
    /// Location of the timed body.
    pub func: FunctionLoc<'db>,
    /// Warmed memoized inference result.
    pub memoized: Arc<InferenceResult<'db>>,
    /// Fresh result from the timed uncached inference pass.
    pub uncached: Arc<InferenceResult<'db>>,
    /// Seconds spent in the uncached inference pass.
    pub seconds: f64,
}

/// Warm every prerequisite for each body untimed, then time
/// `vlie_inference_bodies::inference_uncached` cold for that body. Each
/// result is delivered before the next body's measurement.
pub fn time_bodies<'db, 'a>(
    db: &'db VlieDatabase,
    bodies: &'a [(SourceFile, FunctionLoc<'db>)],
) -> impl Iterator<Item = BodySample<'db>> + 'a
where
    'db: 'a,
{
    bodies.iter().copied().map(move |(source, func)| {
        // Warm every prerequisite this body reads — including body-only
        // library stubs, supertype hierarchies across incomplete edges,
        // implicit return types of callees, and LRU-bounded queries — outside
        // the timed interval.
        let memoized = vlie_inference_bodies::inference(db, func);
        let _ = vlie_name_resolution::file_import_map(db, source);
        let _ = vlie_hir_queries::function_body(db, func);

        let started = Instant::now();
        let uncached = std::hint::black_box(vlie_inference_bodies::inference_uncached(db, func));
        let seconds = started.elapsed().as_secs_f64();
        BodySample {
            func,
            memoized,
            uncached,
            seconds,
        }
    })
}

/// Each project's body percentiles beside the target.
pub fn render_report(record: &Record) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{}", record.conditions.describe());
    for project in &record.projects {
        let _ = writeln!(out);
        let bodies = project
            .figure("bodies")
            .and_then(Figure::stats)
            .map_or(0.0, |stats| stats.min);
        let _ = writeln!(out, "{} ({bodies:.0} bodies)", project.name);
        let _ = writeln!(
            out,
            "  {:<20} {:>9} {:>9} {:>9} {:>9}  {:>9}",
            "pass", "p50", "p95", "p99", "max", "budget"
        );
        let mut line = format!("  {:<20}", "infer");
        let mut worst_spread = 0.0_f64;
        for (label, _) in PERCENTILES {
            let stats = project
                .figure(&format!("infer:{label}"))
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
            BUDGET * 1e6,
            worst_spread * 100.0
        );
        let _ = writeln!(out, "{line}");
    }
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "budget: infer REQ-3901 — target measured locally; nothing gates on it"
    );
    out
}
