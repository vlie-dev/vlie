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

use std::time::Instant;

use std::fmt::Write as _;

use anyhow::{Context, Result, bail};
use clap::Args;
use vlie_cfg_queries::FlowBody;

use super::probe::{self, Selected};
use vlie_bench_harness::record::{Conditions, Figure, ProjectRecord, Record, Unit};
use vlie_bench_interactive::lsp::percentile;

/// A flow pass and its per-body budget, in seconds.
struct Pass {
    name: &'static str,
    budget: f64,
    requirement: &'static str,
}

const PASSES: [Pass; 4] = [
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
const PERCENTILES: [(&str, f64); 4] = [("p50", 0.50), ("p95", 0.95), ("p99", 0.99), ("max", 1.0)];

#[derive(Args)]
pub(crate) struct FlowArgs {
    /// Measure one corpus project, by name, instead of the probe set.
    #[arg(long)]
    project: Option<String>,
    /// Timed passes over every body; the minimum of each percentile is
    /// reported, with its spread.
    #[arg(long, default_value_t = 5)]
    runs: usize,
    /// Analysis workers while the project loads.
    #[arg(long)]
    jobs: Option<usize>,
    /// The name the results are saved under in `target/bench/`.
    #[arg(long)]
    label: Option<String>,
}

pub(crate) fn run(args: FlowArgs) -> Result<()> {
    if args.runs == 0 {
        bail!("--runs must be at least 1");
    }
    let root = probe::workspace_root()?;
    let profile = probe::own_profile();
    if profile != "dist" {
        eprintln!(
            "warning: measuring the `{profile}` build; for a quotable figure run \
             `cargo xtask bench flow` from a `--profile dist` build"
        );
    }
    let selected = probe::select(&root, args.project.as_deref())?;
    let conditions = Conditions::current(&profile, args.jobs, false);
    let mut projects = Vec::new();
    for project in &selected {
        eprintln!(
            "timing flow passes on {} ({} runs)...",
            project.name, args.runs
        );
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
    println!();
    println!("saved {}", path.display());
    Ok(())
}

/// Run [`measure`] with the analysis thread stack size, which the shared
/// recursion budget for parsing and HIR lowering assumes.
fn measure_on_analysis_stack(project: &Selected, args: &FlowArgs) -> Result<Vec<Figure>> {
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
fn measure(project: &Selected, args: &FlowArgs) -> Result<Vec<Figure>> {
    let session = vlied::Session::open(&project.dir, None, args.jobs, |warning| {
        eprintln!("warning: {warning}");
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
    println!("{}", record.conditions.describe());
    for project in &record.projects {
        println!();
        let bodies = project
            .figure("bodies")
            .and_then(Figure::stats)
            .map_or(0.0, |stats| stats.min);
        println!("{} ({bodies:.0} bodies)", project.name);
        println!(
            "  {:<20} {:>9} {:>9} {:>9} {:>9}  {:>9}",
            "pass", "p50", "p95", "p99", "max", "budget"
        );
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
            println!("{line}");
        }
    }
    println!();
    println!(
        "budgets: {} — targets measured locally; nothing gates on them",
        PASSES
            .iter()
            .map(|pass| format!("{} {}", pass.name, pass.requirement))
            .collect::<Vec<_>>()
            .join(", ")
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentile_takes_the_nearest_rank() {
        let samples: Vec<f64> = (1..=100).rev().map(f64::from).collect();
        assert_eq!(percentile(&samples, 0.50), 50.0);
        assert_eq!(percentile(&samples, 0.95), 95.0);
        assert_eq!(percentile(&samples, 0.99), 99.0);
        assert_eq!(percentile(&samples, 1.0), 100.0);
        assert_eq!(percentile(&[7.0], 0.5), 7.0);
        assert!(percentile(&[], 0.5).is_nan());
    }

    #[test]
    fn the_budgets_are_the_requirements_numbers() {
        let budgets: Vec<f64> = PASSES.iter().map(|pass| pass.budget * 1000.0).collect();
        assert_eq!(budgets, [1.0, 0.5, 0.5, 0.1]);
    }

    /// A project of one Java and one Kotlin file has a body in each, and every
    /// pass reports every percentile once per run.
    #[test]
    fn measure_times_every_pass_on_a_java_and_a_kotlin_body() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("A.java"),
            "class A { int f(int n) { int x; if (n > 0) { x = 1; } else { x = 2; } return x; } }\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("B.kt"),
            "fun g(n: Int): Int { val x: Int; if (n > 0) { x = 1 } else { x = 2 }; return x }\n",
        )
        .unwrap();
        let project = Selected {
            language: None,
            name: "tiny".to_string(),
            dir: dir.path().to_path_buf(),
            question: "",
            expect_movement: true,
        };
        let args = FlowArgs {
            project: None,
            runs: 2,
            jobs: Some(1),
            label: None,
        };
        let figures = measure(&project, &args).unwrap();
        let bodies = figures.iter().find(|f| f.name == "bodies").unwrap();
        assert_eq!(bodies.samples[0], 3.0, "{bodies:?}");
        for pass in &PASSES {
            for (label, _) in PERCENTILES {
                let figure = figures
                    .iter()
                    .find(|f| f.name == format!("{}:{label}", pass.name))
                    .unwrap();
                assert_eq!(figure.samples.len(), 2);
            }
        }
    }

    fn project_of(files: &[(&str, &str)]) -> (tempfile::TempDir, Selected) {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in files {
            std::fs::write(dir.path().join(name), text).unwrap();
        }
        let project = Selected {
            language: None,
            name: "tiny".to_string(),
            dir: dir.path().to_path_buf(),
            question: "",
            expect_movement: true,
        };
        (dir, project)
    }

    fn args() -> FlowArgs {
        FlowArgs {
            project: None,
            runs: 1,
            jobs: Some(1),
            label: None,
        }
    }

    fn body_count(figures: &[Figure]) -> f64 {
        figures.iter().find(|f| f.name == "bodies").unwrap().samples[0]
    }

    /// An abstract method and a field without an initializer have no body, so
    /// they are not timed as one.
    #[test]
    fn a_declaration_with_no_body_is_not_counted() {
        let (_dir, project) = project_of(&[(
            "A.java",
            "abstract class A { int field; abstract int f(); interface I { void g(); } int h() { return 1; } }\n",
        )]);
        let figures = measure_on_analysis_stack(&project, &args()).unwrap();
        // `h` and the default constructor have bodies.
        assert_eq!(body_count(&figures), 2.0);
    }

    /// A body nested to the depth budget lowers on the measuring thread's
    /// stack, which the main thread's would overflow.
    #[test]
    fn a_deeply_nested_body_is_measured() {
        let depth = 1_500;
        let mut text = String::from("class A { void f(int n) {\n");
        text.push_str(&"if (n > 0) {\n".repeat(depth));
        text.push_str(&"}\n".repeat(depth));
        text.push_str("} }\n");
        let (_dir, project) = project_of(&[("A.java", &text)]);
        let figures = measure_on_analysis_stack(&project, &args()).unwrap();
        assert_eq!(body_count(&figures), 2.0);
    }
}
