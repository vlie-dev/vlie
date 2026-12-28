// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask bench infer`: how long type inference takes on one function
//! body (REQ-3901).
//!
//! `vlie check` times whole-project analysis, which averages slow inference
//! paths into parsing, resolution, stub decoding and flow. This loads each
//! probe project once in process and, for each timed run, rebuilds a fresh
//! `VlieDatabase` from the loaded inputs via `VlieDatabase::rebuild_into`.
//!
//! Why a fresh rebuilt database per run instead of a revision bump or LRU
//! eviction:
//!
//! - A revision bump without mutating inputs leaves every memo valid through
//!   Salsa's durability and early-cutoff validation, so `vlie_infer::inference`
//!   would return a memo hit instead of running.
//! - `inference_cyclic` has no LRU (fixpoint queries are never evicted), so
//!   `gc_sweep` cannot clear cyclic inference memos.
//! - Rebuilding from the loaded inputs starts every `inference_acyclic` and
//!   `inference_cyclic` memo cold without repeating disk I/O, VFS scanning or
//!   classpath discovery.
//!
//! Before timing any body in a run, every prerequisite is forced untimed on
//! that run's database: item trees, the workspace declaration index and shared
//! queries, file import maps, declared type declarations, and supertypes
//! (which also decode referenced classpath stubs). Immediately before timing
//! each body, its `file_import_map` and `function_body` are warmed untimed so
//! their `lru = 128` caps never evict a body's lowered HIR or import map and
//! charge parsing or lowering to inference. Declarations without a body
//! (abstract methods, bodiless interface methods, fields without initializers)
//! are excluded.
//!
//! A typical function is defined as the median (`p50`) body, and the report
//! prints `p50`, `p95`, `p99` and `max` beside the 1 ms target (`BUDGET =
//! 0.001`). The budget is a target: figures are reported against it and
//! nothing gates on them.

use std::fmt::Write as _;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use clap::Args;
use vlie_common::Language;
use vlie_def::ClassViewKey;
use vlie_hir::FunctionLoc;
use vlie_salsa::{Db, SourceFile, VlieDatabase};

use super::lsp::percentile;
use super::probe::{self, Selected};
use super::record::{Conditions, Figure, ProjectRecord, Record, Unit};

/// Per-function type inference target, in seconds (REQ-3901: under 1 ms).
const BUDGET: f64 = 0.001;

/// The body percentiles each run reports.
const PERCENTILES: [(&str, f64); 4] = [("p50", 0.50), ("p95", 0.95), ("p99", 0.99), ("max", 1.0)];

#[derive(Args)]
pub(crate) struct InferArgs {
    /// Measure one corpus project, by name, instead of the probe set.
    #[arg(long)]
    project: Option<String>,
    /// Timed cold passes over every body; the minimum of each percentile is
    /// reported, with its spread.
    #[arg(long, default_value_t = 3)]
    runs: usize,
    /// Analysis workers while the project loads.
    #[arg(long)]
    jobs: Option<usize>,
    /// The name the results are saved under in `target/bench/`.
    #[arg(long)]
    label: Option<String>,
}

pub(crate) fn run(args: InferArgs) -> Result<()> {
    if args.runs == 0 {
        bail!("--runs must be at least 1");
    }
    let root = probe::workspace_root()?;
    let profile = probe::own_profile();
    if profile != "dist" {
        eprintln!(
            "warning: measuring the `{profile}` build; for a quotable figure run \
             `cargo xtask bench infer` from a `--profile dist` build"
        );
    }
    let selected = probe::select(&root, args.project.as_deref())?;
    let conditions = Conditions::current(&profile, args.jobs, false);
    let mut projects = Vec::new();
    for project in &selected {
        eprintln!(
            "timing type inference on {} ({} runs)...",
            project.name, args.runs
        );
        projects.push(ProjectRecord {
            name: project.name.clone(),
            figures: measure_on_analysis_stack(project, &args)?,
        });
    }
    let record = Record {
        kind: "infer".to_string(),
        label: args.label.unwrap_or_else(|| "infer".to_string()),
        conditions,
        projects,
    };
    report(&record);
    let path = record.save(&root)?;
    println!();
    println!("saved {}", path.display());
    Ok(())
}

/// Run `measure` with the analysis thread stack size, which the shared
/// recursion budget for parsing, HIR lowering and inference assumes.
fn measure_on_analysis_stack(project: &Selected, args: &InferArgs) -> Result<Vec<Figure>> {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("bench-infer".to_string())
            .stack_size(vlie_common::depth::stack_size())
            .spawn_scoped(scope, || measure(project, args))
            .context("starting the measuring thread")?
            .join()
            .map_err(|_| anyhow::anyhow!("the measuring thread panicked"))?
    })
}

/// Every function body of `project`, timed cold `args.runs` times, as one
/// figure per percentile with one sample per run, plus the body count.
fn measure(project: &Selected, args: &InferArgs) -> Result<Vec<Figure>> {
    let session = vlied::Session::open(&project.dir, None, args.jobs, |warning| {
        eprintln!("warning: {warning}");
    })
    .with_context(|| format!("loading {}", project.dir.display()))?;

    let files = session.files();
    let mut runs = Vec::with_capacity(args.runs);
    let mut body_count = 0usize;
    for _ in 0..args.runs {
        let db = session.database().rebuild_into(VlieDatabase::new());
        let samples = time_cold_run(&db, files);
        if samples.is_empty() {
            bail!("{} has no function body to time", project.name);
        }
        body_count = samples.len();
        runs.push(samples);
    }

    let mut figures = vec![Figure::new("bodies", Unit::Count, vec![body_count as f64])];
    for (label, quantile) in PERCENTILES {
        let samples = runs.iter().map(|run| percentile(run, quantile)).collect();
        figures.push(Figure::new(
            format!("infer:{label}"),
            Unit::Seconds,
            samples,
        ));
    }
    Ok(figures)
}

/// Warm every prerequisite untimed on a cold database, then time
/// `vlie_infer::inference` on each function body that has a body expression.
fn time_cold_run(db: &VlieDatabase, files: &[vlie_common::FileId]) -> Vec<f64> {
    // 1. Force item trees for every indexed file.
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
        vlie_def::queries::item_tree(db, source);
        sources.push((file, source));
    }

    // 2. Force the workspace declaration index and shared workspace queries.
    vlie_analysis::warm_shared_queries(db);

    // 3. Force import maps, type declarations, supertypes and referenced stubs.
    for &(file, source) in &sources {
        let view = ClassViewKey::of_file(db, file);
        let _ = vlie_resolve::file_import_map(db, source);
        for &tid in vlie_infer::file_named_types(db, source).iter() {
            let _ = vlie_def::type_decl_in(db, view, tid);
            let _ = vlie_infer::supertypes_resolved(db, view, tid);
        }
    }

    // 4. Collect every function and field initializer that has a body.
    let mut bodies: Vec<(SourceFile, FunctionLoc<'_>)> = Vec::new();
    for &(_, source) in &sources {
        let functions = vlie_hir::file_functions(db, source);
        let initializers = vlie_hir::file_field_initializers(db, source);
        for func in functions.into_iter().chain(initializers) {
            if vlie_hir::function_body(db, func).body.body_expr.is_some() {
                bodies.push((source, func));
            }
        }
    }

    // 5. Time cold inference per body, warming LRU-bounded prerequisites right
    //    before each body so eviction never charges parsing or lowering to it.
    let mut samples = Vec::with_capacity(bodies.len());
    for (source, func) in bodies {
        let _ = vlie_resolve::file_import_map(db, source);
        let _ = vlie_hir::function_body(db, func);
        let started = Instant::now();
        std::hint::black_box(vlie_infer::inference(db, func));
        samples.push(started.elapsed().as_secs_f64());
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
        println!("{line}");
    }
    println!();
    println!("budget: infer REQ-3901 — target measured locally; nothing gates on it");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project_of(files: &[(&str, &str)]) -> (tempfile::TempDir, Selected) {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in files {
            std::fs::write(dir.path().join(name), text).unwrap();
        }
        let project = Selected {
            name: "tiny".to_string(),
            dir: dir.path().to_path_buf(),
            question: "",
            expect_movement: true,
        };
        (dir, project)
    }

    fn args(runs: usize) -> InferArgs {
        InferArgs {
            project: None,
            runs,
            jobs: Some(1),
            label: None,
        }
    }

    fn body_count(figures: &[Figure]) -> f64 {
        figures.iter().find(|f| f.name == "bodies").unwrap().samples[0]
    }

    #[test]
    fn the_budget_is_the_requirements_number() {
        assert_eq!(BUDGET * 1000.0, 1.0);
    }

    /// A project of one Java and one Kotlin file has bodies in both languages,
    /// and every percentile reports one finite sample per run.
    #[test]
    fn measure_times_a_java_and_a_kotlin_body() {
        let (_dir, project) = project_of(&[
            (
                "A.java",
                "class A { int f(int n) { int x = n + 1; return x; } }\n",
            ),
            ("B.kt", "fun g(n: Int): Int { val x = n + 1; return x }\n"),
        ]);
        let figures = measure_on_analysis_stack(&project, &args(2)).unwrap();
        // `A.f`, `A`'s default constructor, and `g` each have a body.
        assert_eq!(body_count(&figures), 3.0);
        for (label, _) in PERCENTILES {
            let figure = figures
                .iter()
                .find(|f| f.name == format!("infer:{label}"))
                .unwrap();
            assert_eq!(figure.samples.len(), 2);
            assert!(figure.samples.iter().all(|s| s.is_finite() && *s >= 0.0));
        }
    }

    /// Abstract methods, interface declarations without bodies, and fields
    /// without initializers are not counted as bodies in Java or Kotlin.
    #[test]
    fn a_declaration_with_no_body_is_not_counted() {
        let (_dir, java_project) = project_of(&[(
            "A.java",
            "abstract class A { int field; abstract int f(); interface I { void g(); } int h() { return 1; } }\n",
        )]);
        let java_figures = measure_on_analysis_stack(&java_project, &args(1)).unwrap();
        // `h` and the default constructor have bodies.
        assert_eq!(body_count(&java_figures), 2.0);

        let (_dir, kt_project) = project_of(&[(
            "B.kt",
            "interface I { fun f(): Int }\nabstract class C { abstract val p: Int; abstract fun g(): Int; fun h(): Int = 1 }\n",
        )]);
        let kt_figures = measure_on_analysis_stack(&kt_project, &args(1)).unwrap();
        // Only `h` (plus `C`'s default constructor if lowered as a body) is counted;
        // none of the three bodiless declarations `I.f`, `C.p`, or `C.g` is counted.
        let count = body_count(&kt_figures);
        assert!(
            (1.0..=2.0).contains(&count),
            "expected only concrete bodies, got {count}"
        );
    }

    fn bodies_inferred() -> u64 {
        vlie_infer::counters::snapshot()
            .into_iter()
            .find(|c| c.name == "bodies_inferred")
            .unwrap()
            .value
    }

    /// Rebuilding a fresh database per run executes inference cold on every
    /// run rather than returning cached memos from the first run.
    #[test]
    fn each_run_infers_every_body_cold() {
        let (_dir, project) = project_of(&[
            ("A.java", "class A { int f(int n) { return n + 1; } }\n"),
            ("B.kt", "fun g(n: Int) = n + 1\n"),
        ]);
        let before = bodies_inferred();
        let figures = measure_on_analysis_stack(&project, &args(2)).unwrap();
        let after = bodies_inferred();
        let bodies = body_count(&figures) as u64;
        assert!(
            after - before >= bodies * 2,
            "expected at least {} cold inferences across 2 runs, saw {}",
            bodies * 2,
            after - before
        );
    }

    /// A body nested to the depth budget lowers and infers on the measuring
    /// thread's stack, which the main thread's would overflow.
    #[test]
    fn a_deeply_nested_body_is_measured() {
        let depth = 1_500;
        let mut text = String::from("class A { void f(int n) {\n");
        text.push_str(&"if (n > 0) {\n".repeat(depth));
        text.push_str(&"}\n".repeat(depth));
        text.push_str("} }\n");
        let (_dir, project) = project_of(&[("A.java", &text)]);
        let figures = measure_on_analysis_stack(&project, &args(1)).unwrap();
        assert_eq!(body_count(&figures), 2.0);
    }
}
