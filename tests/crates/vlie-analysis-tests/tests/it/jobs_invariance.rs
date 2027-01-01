// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Analysis must produce identical diagnostics at every worker count.
//!
//! This is the one class of concurrency bug that changes *results* rather than
//! timing, so a benchmark cannot see it and a slow test suite will not either —
//! it needs its own assertion.
//!
//! Mutually recursive bodies are the sharp case. They form Salsa query cycles,
//! recovered through `infer_body_cycle_initial` and
//! `implicit_return_cycle_initial`, and cycle recovery interacting with
//! cross-thread query blocking is the subtlest area in any Salsa system: which
//! thread reaches the cycle first, and therefore which query heads it, is not
//! deterministic. If any observable depends on that, it shows up here as a
//! diagnostic that appears at one job count and not another.
//!
//! Every case is exercised at 1, 2 and 8 workers and repeated, because a
//! scheduling-dependent bug that reproduces on one run in five is exactly the
//! kind that never reproduces locally. Every run, the serial baseline
//! included, analyzes a fresh database: runs sharing one would let the first
//! run's memos answer for every later one, and a cycle forced once serially
//! would never be recovered in parallel at all.

use std::fmt::Write as _;

use vlie_analysis::{Jobs, Schedule, UnitReport, diagnostics_for};
use vlie_core::Language;
use vlie_diagnostics::Diagnostic;
use vlie_gold::{FileText, GoldWriter};

/// Job counts every case runs at.
///
/// 1 and 2 are separate cases rather than "serial and parallel": `Jobs::Serial`
/// is a genuinely different code path from a pool, and two workers is the
/// smallest pool that can interleave at all. 8 is there because some orderings
/// only appear with enough workers to produce them.
const JOB_COUNTS: [usize; 3] = [1, 2, 8];

/// Runs per job count. A scheduling-dependent result is rarely deterministic,
/// so one run of each is not evidence.
const REPEATS: usize = 5;

/// The diagnostics gold suite's type-inference themes, which hold the
/// recursion fixtures.
const JAVA_THEME: &str = "tests/diagnostics/java/10-type-inference";
const KOTLIN_THEME: &str = "tests/diagnostics/kotlin/10-type-inference";

/// A batch to analyze: fixture text, split into files at
/// `// ===== file: <name> =====` markers, and the name of a file with none.
struct Batch {
    source: String,
    name: String,
}

impl Batch {
    /// A batch of inline sources, each named for its language.
    fn inline(sources: &[(&str, Language)]) -> Self {
        let mut source = String::new();
        for (i, (text, language)) in sources.iter().enumerate() {
            let extension = match language {
                Language::Kotlin => "kt",
                _ => "java",
            };
            writeln!(source, "// ===== file: F{i}.{extension} =====\n{text}")
                .expect("writing to a String cannot fail");
        }
        Batch {
            source,
            name: "Batch.java".to_owned(),
        }
    }

    /// A fixture of the diagnostics gold suite, every file of it.
    fn fixture(theme: &str, name: &str) -> Self {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../..")
            .join(theme)
            .join(name);
        let source = vlie_gold::read_fixture(&path)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
        Batch {
            source,
            name: name.to_owned(),
        }
    }

    /// Analyze every file of the batch on a fresh database, in fixture order,
    /// through the longest-first driver `vlie check` uses.
    fn analyze(&self, jobs: Jobs) -> (GoldWriter, Vec<UnitReport>) {
        self.analyze_with(&Schedule::LongestFirst, jobs)
    }

    /// Analyze every file of the batch on a fresh database, in fixture order,
    /// under `schedule`.
    fn analyze_with(&self, schedule: &Schedule, jobs: Jobs) -> (GoldWriter, Vec<UnitReport>) {
        let language = if self.name.ends_with(".kt") {
            Language::Kotlin
        } else {
            Language::Java
        };
        // The writer loads each file under its marker name and seals the
        // workspace; an unsealed one analyzes every file clean.
        let writer = GoldWriter::new(&self.source, &self.name, language);
        let units: Vec<_> = (0..writer.files().len())
            .map(|i| writer.source_file(i))
            .collect();
        let reports = diagnostics_for(writer.test_db().db(), &units, schedule, jobs)
            .expect("a batch check has no writer, so nothing can cancel it");
        assert!(
            reports.iter().map(|r| r.unit).eq(units.iter().copied()),
            "{}: reports must come back in caller order",
            self.name
        );
        (writer, reports)
    }
}

/// Every diagnostic of each unit, complete and in order: kind, range,
/// arguments and context, so nothing a caller can see is left out.
fn render(reports: &[UnitReport]) -> Vec<Vec<String>> {
    reports
        .iter()
        .map(|report| {
            report
                .diagnostics
                .iter()
                .map(|d| format!("{d:?}"))
                .collect()
        })
        .collect()
}

/// Each diagnostic as `CODE@line:column`, its start counted in the whole
/// fixture, file after file.
fn located(writer: &GoldWriter, reports: &[UnitReport]) -> Vec<String> {
    let at = |file: usize, diag: &Diagnostic| {
        let file = &writer.files()[file];
        let text = FileText {
            content: &file.content,
            first_line: file.first_line,
        };
        let start = text.line_col(u32::from(diag.range.start()) as usize);
        format!("{}@{start}", diag.code())
    };
    reports
        .iter()
        .enumerate()
        .flat_map(|(file, report)| report.diagnostics.iter().map(move |d| at(file, d)))
        .collect()
}

/// Assert that `batch` analyzes identically at every job count, repeatedly,
/// each run on a fresh database, and return where the agreed diagnostics are.
fn assert_jobs_invariant(batch: &Batch) -> Vec<String> {
    let (writer, baseline) = batch.analyze(Jobs::Serial);
    let expected = render(&baseline);
    for jobs in JOB_COUNTS {
        for run in 0..REPEATS {
            let (_, reports) = batch.analyze(Jobs::pool(jobs));
            assert_eq!(
                render(&reports),
                expected,
                "{}: diagnostics differ at {jobs} job(s), run {run}",
                batch.name
            );
        }
    }
    located(&writer, &baseline)
}

/// The recursion fixtures of the gold suite, each with every diagnostic it
/// reports across all of its files, which the gold, analyzing only a
/// fixture's last file, can't state for the earlier ones. Direct and
/// indirect cycles, within one file and across files, in both languages.
///
/// The Kotlin cycles are Salsa cycles of implicit return types and report
/// K10001 on every member, and calls to an overload with a declared return
/// type, whose implicit-typed sibling is a candidate never chosen, report
/// none; the Java bodies infer `var` locals through methods with declared
/// return types, the control, and report the one mismatch each states.
const RECURSION_FIXTURES: [(&str, &str, &[&str]); 14] = [
    (
        KOTLIN_THEME,
        "NoInformationForTypeParameter_targeted-generic-overload-probe.kt",
        &[],
    ),
    (
        KOTLIN_THEME,
        "RecursionInImplicitTypes_generic-self-recursion.kt",
        &["K10001@3:13"],
    ),
    (
        KOTLIN_THEME,
        "RecursionInImplicitTypes_self-recursion.kt",
        &["K10001@3:9"],
    ),
    (
        KOTLIN_THEME,
        "RecursionInImplicitTypes_member-self-recursion.kt",
        &["K10001@4:16"],
    ),
    (
        KOTLIN_THEME,
        "RecursionInImplicitTypes_mutual-recursion-mutually-recursive-implicit-returns-are-flagged.kt",
        &["K10001@3:9", "K10001@5:9"],
    ),
    (
        KOTLIN_THEME,
        "RecursionInImplicitTypes_mutual-recursion-cross-file-mutually-recursive-implicit-returns-are-flagged.kt",
        &["K10001@4:9", "K10001@6:9"],
    ),
    (
        KOTLIN_THEME,
        "RecursionInImplicitTypes_indirect-recursion-indirect-recursive-implicit-returns-are-flagged.kt",
        &["K10001@3:9", "K10001@5:9", "K10001@7:9"],
    ),
    (
        KOTLIN_THEME,
        "RecursionInImplicitTypes_indirect-recursion.kt",
        &["K10001@4:9", "K10001@6:9", "K10001@8:9"],
    ),
    (
        KOTLIN_THEME,
        "RecursionInImplicitTypes_call-into-cycle-calls-reaching-an-implicit-return-cycle-are-flagged.kt",
        &[
            "K10001@4:9",
            "K10001@6:9",
            "K10001@8:11",
            "K10001@10:11",
            "K10001@12:16",
            "K10001@14:9",
            "K10001@14:11",
        ],
    ),
    (
        KOTLIN_THEME,
        "RecursionInImplicitTypes_call-to-an-overload-with-declared-type.kt",
        &[],
    ),
    (
        JAVA_THEME,
        "MutuallyRecursiveVarInitializers.java",
        &["J08001@10:20"],
    ),
    (
        JAVA_THEME,
        "CrossFileMutuallyRecursiveVarInitializers.java",
        &["J08001@13:20"],
    ),
    (
        JAVA_THEME,
        "IndirectRecursiveVarInitializers.java",
        &["J08001@16:20"],
    ),
    (
        JAVA_THEME,
        "CrossFileIndirectRecursiveVarInitializers.java",
        &["J08001@20:20"],
    ),
];

/// Every recursion fixture reports the same complete diagnostics at every
/// job count, and they are the ones it states, at the places it states.
#[test]
fn gold_recursion_fixtures_are_jobs_invariant() {
    for (theme, name, expected) in RECURSION_FIXTURES {
        let located = assert_jobs_invariant(&Batch::fixture(theme, name));
        assert_eq!(located, expected, "{name}");
    }
}

/// Java methods with declared return types recurse without forming an
/// inference cycle, which is exactly why they belong here: they are the
/// control. If these ever start differing across job counts, the cause is not
/// cycle recovery.
#[test]
fn java_mutual_recursion_is_jobs_invariant() {
    let located = assert_jobs_invariant(&Batch::inline(&[(
        "class R {\n  int a(int n) { return n <= 0 ? 0 : b(n - 1); }\n  \
         int b(int n) { return n <= 0 ? 0 : a(n - 1); }\n}\n",
        Language::Java,
    )]));
    assert!(located.is_empty(), "{located:?}");
}

/// Java classes that reference each other across files, so the supertype and
/// member lookups cross file boundaries while bodies are analyzed in parallel.
#[test]
fn java_cross_file_recursion_is_jobs_invariant() {
    let located = assert_jobs_invariant(&Batch::inline(&[
        (
            "class A { B b; int go() { return b.back(); } }",
            Language::Java,
        ),
        (
            "class B { A a; int back() { return a.go(); } }",
            Language::Java,
        ),
    ]));
    assert!(located.is_empty(), "{located:?}");
}

/// A batch mixing a syntax error, a clean file, a Kotlin cycle and
/// unreachable code, so the assertion is not satisfied by every file being
/// clean: a jobs-invariance check that only ever compares empty lists proves
/// nothing.
#[test]
fn batch_with_diagnostics_is_jobs_invariant() {
    let located = assert_jobs_invariant(&Batch::inline(&[
        ("class Broken { \u{0007} }", Language::Java),
        ("class Clean {}", Language::Java),
        ("fun a() = b()\nfun b() = a()\n", Language::Kotlin),
        (
            "class Dead { int g() { return 1; int x = 2; return x; } }",
            Language::Java,
        ),
    ]));
    assert_eq!(
        located,
        [
            "J00002@2:16",
            "J01053@3:1",
            "K10001@6:9",
            "K10001@7:9",
            "J20001@10:38"
        ]
    );
}

/// Body-granular forcing changes *when* inference runs, never *what* it
/// concludes. A memo that answered differently depending on the order it was
/// forced in would be an invalidation bug, and this is the cheapest place to
/// notice one: longest-first, at every job count, reports what the plain
/// caller-order schedule reports serially.
#[test]
fn longest_first_reports_what_the_given_schedule_reports() {
    let batch = Batch::inline(&[
        ("class A { \u{0007} }", Language::Java),
        (
            "class B { int b() { return 1; int y = 2; return y; } }",
            Language::Java,
        ),
        ("class C {}", Language::Java),
    ]);
    let given = render(&batch.analyze_with(&Schedule::Given, Jobs::Serial).1);
    assert!(
        given.iter().any(|unit| !unit.is_empty()),
        "the comparison below would be vacuous with no diagnostics anywhere"
    );
    for jobs in [Jobs::Serial, Jobs::pool(2), Jobs::pool(4)] {
        assert_eq!(render(&batch.analyze(jobs).1), given, "at {jobs:?}");
    }
}

#[test]
fn analysis_workers_inherit_the_callers_tracing_context() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::registry::LookupSpan;

    #[derive(Default)]
    struct WorkerEvents {
        total: AtomicUsize,
        under_parent: AtomicUsize,
    }
    struct Observe(Arc<WorkerEvents>);
    impl<S: tracing::Subscriber + for<'a> LookupSpan<'a>> tracing_subscriber::Layer<S> for Observe {
        fn on_event(
            &self,
            event: &tracing::Event<'_>,
            ctx: tracing_subscriber::layer::Context<'_, S>,
        ) {
            if event.metadata().target() == vlie_runtime::stage_spans::TARGET
                && std::thread::current()
                    .name()
                    .is_some_and(|name| name.starts_with("vlie-analysis-"))
            {
                self.0.total.fetch_add(1, Ordering::Relaxed);
                if ctx
                    .event_scope(event)
                    .is_some_and(|scope| scope.from_root().any(|span| span.name() == "batch"))
                {
                    self.0.under_parent.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
    }
    // With a single dispatcher alive, `tracing` decides whether an event is on
    // from the thread that reaches it first, which can belong to another test
    // that has none. A second one makes it ask them all.
    let _second = tracing::Dispatch::new(tracing_subscriber::registry());
    for schedule in [Schedule::Given, Schedule::LongestFirst] {
        let events = Arc::new(WorkerEvents::default());
        let subscriber = tracing_subscriber::registry().with(Observe(Arc::clone(&events)));
        tracing::subscriber::with_default(subscriber, || {
            let _batch = tracing::debug_span!("batch").entered();
            let batch = Batch::inline(&[
                ("class A { int f(int x) { return x + 1; } }", Language::Java),
                ("class B { fun g(x: Int): Int = x + 1 }", Language::Kotlin),
            ]);
            batch.analyze_with(&schedule, Jobs::pool(2));
        });
        let total = events.total.load(Ordering::Relaxed);
        assert!(total > 0);
        assert_eq!(events.under_parent.load(Ordering::Relaxed), total);
    }
}
