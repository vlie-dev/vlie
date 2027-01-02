// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use parking_lot::Mutex;

use std::sync::Arc;
use vlie_bench::bench::infer::{
    BUDGET, InferArgs, PERCENTILES, body_figures, build_record, collect_bodies,
    measure_on_analysis_stack, render_report, time_bodies,
};
use vlie_bench::bench::probe::Selected;
use vlie_bench_harness::record::{Conditions, Figure, ProjectRecord, Record, Unit};
use vlie_salsa::VlieDatabase;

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
    let session = vlied_check::Session::open(&kt_project.dir, None, Some(1), |_| {}).unwrap();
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
    let session = vlied_check::Session::open(&project.dir, None, Some(1), |_| {}).unwrap();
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
    let run1: Vec<_> = time_bodies(db, &bodies)
        .map(|sample| {
            let (func, memoized, uncached) = (sample.func, &sample.memoized, &sample.uncached);
            assert!(
                !Arc::ptr_eq(memoized, uncached),
                "run 1 returned the memoized InferenceResult for {func:?}"
            );
            run1_results.push((func, Arc::clone(uncached)));
            sample.seconds
        })
        .collect();
    assert_eq!(run1.len(), bodies.len());

    let mut run2_index = 0usize;
    let run2: Vec<_> = time_bodies(db, &bodies)
        .map(|sample| {
            let (func, memoized, uncached) = (sample.func, &sample.memoized, &sample.uncached);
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
            sample.seconds
        })
        .collect();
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
    let session = vlied_check::Session::open(&project.dir, None, Some(1), |_| {}).unwrap();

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

#[test]
fn each_run_gives_one_sample_of_each_percentile() {
    let figures = body_figures(4, &[vec![4.0, 1.0, 3.0, 2.0], vec![8.0]]);
    let found: Vec<(&str, Vec<f64>)> = figures
        .iter()
        .map(|f| (f.name.as_str(), f.samples.clone()))
        .collect();
    assert_eq!(
        found,
        [
            ("bodies", vec![4.0]),
            ("infer:p50", vec![2.0, 8.0]),
            ("infer:p95", vec![4.0, 8.0]),
            ("infer:p99", vec![4.0, 8.0]),
            ("infer:max", vec![4.0, 8.0]),
        ]
    );
}

#[test]
fn the_report_shows_the_worst_spread_and_a_dash_for_a_missing_percentile() {
    let record = Record {
        kind: "infer".into(),
        label: "t".into(),
        gated: false,
        conditions: Conditions::current("debug", None, false),
        projects: vec![ProjectRecord {
            language: None,
            invalid_reason: None,
            name: "tiny".into(),
            figures: vec![
                Figure::new("infer:p50", Unit::Seconds, vec![0.000_020, 0.000_022]),
                Figure::new("infer:p95", Unit::Seconds, vec![0.000_040, 0.000_060]),
            ],
        }],
    };
    let out = render_report(&record);
    assert!(out.contains("tiny (0 bodies)\n"), "{out}");
    assert!(
        out.contains("20.0 µs   40.0 µs         -         -  < 1000 µs  (spread 50%)"),
        "{out}"
    );
}
