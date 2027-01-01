// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask bench infer`: how long type inference takes on one function
//! body (REQ-3901).
//!
//! `vlie check` times whole-project analysis, which averages slow inference
//! paths into parsing, resolution, stub decoding and flow. This loads each
//! probe project once in process via `vlied::Session::open`, forces workspace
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

pub(crate) fn run(args: &InferArgs) -> Result<()> {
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
    let record = build_record(&selected, args, conditions)?;
    report(&record);
    let path = record.save(&root)?;
    println!();
    println!("saved {}", path.display());
    Ok(())
}

/// Measure every selected project and assemble its [`Record`].
fn build_record(selected: &[Selected], args: &InferArgs, conditions: Conditions) -> Result<Record> {
    let mut projects = Vec::new();
    for project in selected {
        eprintln!(
            "timing type inference on {} ({} runs)...",
            project.name, args.runs
        );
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
fn measure_on_analysis_stack(project: &Selected, args: &InferArgs) -> Result<Vec<Figure>> {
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
    let session = vlied::Session::open(&project.dir, None, args.jobs, |warning| {
        eprintln!("warning: {warning}");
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
        run_samples.push(time_bodies(db, &bodies, |_, _, _| {}));
    }

    let mut figures = vec![Figure::new(
        "bodies",
        Unit::Count,
        vec![bodies.len() as f64],
    )];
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
    Ok(figures)
}

/// Force workspace-wide item trees and shared queries untimed, then collect
/// every Java or Kotlin function and field initializer that has a body.
fn collect_bodies<'db>(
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

/// Warm every prerequisite for each body untimed, then time
/// `vlie_inference_bodies::inference_uncached` cold for that body.
///
/// `on_sample` receives each sampled body's location, its warmed memoized
/// result, and the fresh uncached result produced inside the timed interval.
fn time_bodies<'db>(
    db: &'db VlieDatabase,
    bodies: &[(SourceFile, FunctionLoc<'db>)],
    mut on_sample: impl FnMut(FunctionLoc<'db>, &Arc<InferenceResult<'db>>, &Arc<InferenceResult<'db>>),
) -> Vec<f64> {
    let mut samples = Vec::with_capacity(bodies.len());
    for &(source, func) in bodies {
        // Warm every prerequisite this body reads — including body-only
        // library stubs, supertype hierarchies across incomplete edges,
        // implicit return types of callees, and LRU-bounded queries — outside
        // the timed interval.
        let memoized = vlie_inference_bodies::inference(db, func);
        let _ = vlie_name_resolution::file_import_map(db, source);
        let _ = vlie_hir_queries::function_body(db, func);

        let started = Instant::now();
        let uncached = std::hint::black_box(vlie_inference_bodies::inference_uncached(db, func));
        samples.push(started.elapsed().as_secs_f64());

        on_sample(func, &memoized, &uncached);
    }
    samples
}

fn report(record: &Record) {
    print!("{}", render_report(record));
}

fn render_report(record: &Record) -> String {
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

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use parking_lot::Mutex;

    use super::*;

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
        let session = vlied::Session::open(&kt_project.dir, None, Some(1), |_| {}).unwrap();
        let db = session.database();
        let bodies = collect_bodies(db, session.files());
        let names: Vec<String> = bodies
            .iter()
            .map(|&(source, func)| {
                let tree = vlie_item_tree::queries::item_tree(db, source);
                func.function_item(db, tree)
                    .map(|f| f.name.to_string())
                    .unwrap_or_else(|| format!("{:?}", func.owner(db)))
            })
            .collect();
        // Only `h` has a body; `I.f`, `C.p`, and `C.g` are excluded.
        assert_eq!(names, vec!["h"]);
        let kt_figures = measure_on_analysis_stack(&kt_project, &args(1)).unwrap();
        assert_eq!(body_count(&kt_figures), 1.0);
    }

    /// Every sampled body executes cold on every run — including a Kotlin
    /// callee whose omitted return type was already read by an earlier caller,
    /// mutually recursive cycles, inferred properties, and Java anonymous
    /// classes — proven per body on the same database via distinct `Arc`
    /// allocations (no global counters).
    #[test]
    fn every_sampled_body_executes_cold_including_linked_callers_and_cycles() {
        let (_dir, project) = project_of(&[
            (
                "CallerCallee.kt",
                concat!(
                    "fun caller() = callee()\n",
                    "fun callee() = 1\n",
                    "fun cycleA() = cycleB()\n",
                    "fun cycleB() = cycleA()\n",
                    "val propA = propB\n",
                    "val propB = 42\n",
                ),
            ),
            (
                "Anon.java",
                "class Anon { Runnable make() { return new Runnable() { public void run() {} }; } }\n",
            ),
        ]);
        let session = vlied::Session::open(&project.dir, None, Some(1), |_| {}).unwrap();
        let db = session.database();
        let bodies = collect_bodies(db, session.files());
        assert!(
            bodies.len() >= 8,
            "expected caller, callee, cycleA, cycleB, propA, propB, Anon ctor, make (got {})",
            bodies.len()
        );

        // Keep run 1's `Arc` allocations live across run 2 so the allocator
        // cannot recycle a freed address and create a false pointer match.
        let mut run1_results = Vec::with_capacity(bodies.len());
        let run1 = time_bodies(db, &bodies, |func, memoized, uncached| {
            assert!(
                !Arc::ptr_eq(memoized, uncached),
                "run 1 returned the memoized InferenceResult for {func:?}"
            );
            run1_results.push((func, Arc::clone(uncached)));
        });
        assert_eq!(run1.len(), bodies.len());

        let mut run2_index = 0usize;
        let run2 = time_bodies(db, &bodies, |func, memoized, uncached| {
            let (prev_func, prev_result) = &run1_results[run2_index];
            run2_index += 1;
            assert_eq!(func, *prev_func);
            assert!(
                !Arc::ptr_eq(memoized, uncached),
                "run 2 returned the memoized InferenceResult for {func:?}"
            );
            assert!(
                !Arc::ptr_eq(prev_result, uncached),
                "run 2 reused run 1's InferenceResult for {func:?}"
            );
        });
        assert_eq!(run2.len(), bodies.len());
    }

    /// Prerequisite queries — including body-only library types (`ArrayList`,
    /// `HashMap`) and supertype edges past an incomplete hierarchy — execute
    /// strictly outside the timed inference window, proven via per-database
    /// Salsa `WillExecute` events.
    #[test]
    fn prerequisites_stay_outside_the_timed_interval() {
        let (_dir, project) = project_of(&[(
            "Deps.java",
            concat!(
                "class Deps {\n",
                "    Object onlyInBody() { return new java.util.ArrayList<String>(); }\n",
                "}\n",
                "class Sub extends MissingBase implements Runnable {\n",
                "    public void run() { new java.util.HashMap<String, Integer>(); }\n",
                "}\n",
            ),
        )]);
        let session = vlied::Session::open(&project.dir, None, Some(1), |_| {}).unwrap();

        let in_timed_window = Arc::new(AtomicBool::new(false));
        let warmup_executes = Arc::new(AtomicUsize::new(0));
        let timed_executes: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));

        let hook_window = Arc::clone(&in_timed_window);
        let hook_warmup = Arc::clone(&warmup_executes);
        let hook_timed = Arc::clone(&timed_executes);
        let fresh = VlieDatabase::with_event_hook(move |event| {
            if let salsa::EventKind::WillExecute { database_key } = event.kind {
                if hook_window.load(Ordering::SeqCst) {
                    hook_timed.lock().push(format!("{database_key:?}"));
                } else {
                    hook_warmup.fetch_add(1, Ordering::SeqCst);
                }
            }
        });
        let db = session.database().rebuild_into(fresh);
        let bodies = collect_bodies(&db, session.files());
        assert_eq!(bodies.len(), 4);

        for &(source, func) in &bodies {
            let memoized = vlie_inference_bodies::inference(&db, func);
            let _ = vlie_name_resolution::file_import_map(&db, source);
            let _ = vlie_hir_queries::function_body(&db, func);

            in_timed_window.store(true, Ordering::SeqCst);
            let uncached = vlie_inference_bodies::inference_uncached(&db, func);
            in_timed_window.store(false, Ordering::SeqCst);

            assert!(!Arc::ptr_eq(&memoized, &uncached));
        }

        assert!(
            warmup_executes.load(Ordering::SeqCst) > 0,
            "expected prerequisite Salsa queries to execute during untimed warm-up"
        );
        let leaked = timed_executes.lock();
        assert!(
            leaked.is_empty(),
            "prerequisite Salsa queries executed inside the timed interval: {leaked:?}"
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

    /// End-to-end report rendering and saved record round-trip preserve the
    /// four percentile labels, the 1 ms budget, and the `REQ-3920` conditions.
    #[test]
    fn report_and_saved_record_include_percentiles_budget_and_conditions() {
        let (_dir, project) = project_of(&[
            ("A.java", "class A { int f(int n) { return n + 1; } }\n"),
            ("B.kt", "fun g(n: Int): Int = n + 1\n"),
        ]);
        let conditions = Conditions {
            revision: "0123456789ab".into(),
            profile: "dist".into(),
            machine: "linux aarch64, 4 cores".into(),
            runner_class: None,
            cpu_model: Some("test".into()),
            jobs: "1".into(),
            cache: "warm".into(),
            load: Some("1.00, 1.50, 2.00".into()),
        };
        let record = build_record(&[project], &args(2), conditions.clone()).unwrap();
        assert_eq!(record.kind, "infer");
        assert_eq!(record.label, "infer");
        assert_eq!(record.conditions, conditions);

        let root = tempfile::tempdir().unwrap();
        let saved_path = record.save(root.path()).unwrap();
        let reloaded = Record::load(root.path(), saved_path.to_str().unwrap()).unwrap();
        assert_eq!(reloaded, record);

        let text = render_report(&reloaded);
        assert!(text.contains(&conditions.describe()), "{text}");
        assert!(text.contains("tiny (3 bodies)"), "{text}");
        for label in ["p50", "p95", "p99", "max"] {
            assert!(text.contains(label), "missing {label} in:\n{text}");
        }
        assert!(text.contains("< 1000 µs"), "{text}");
        assert!(text.contains("REQ-3901"), "{text}");
    }
}
