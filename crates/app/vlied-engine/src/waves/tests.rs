// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::num::NonZeroUsize;
use std::sync::Arc;

use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::VlieDatabase;

use super::*;
use crate::Session;
use crate::check::toolchain_tests::gate_project;
use crate::load::{Loaded, load};

#[test]
fn rebuild_waits_until_usage_exceeds_both_the_ceiling_and_twice_the_baseline() {
    let ceiling = RebuildCeiling {
        structs: 100,
        memos: 50,
    };
    let usage = |structs, memos| vlie_salsa::MemoUsage {
        structs,
        memos,
        bytes: 0,
    };
    let small = usage(20, 10);
    assert!(!ceiling.passed_by(usage(99, 49), small));
    assert!(!ceiling.passed_by(usage(100, 50), small));
    assert!(ceiling.passed_by(usage(101, 49), small));
    assert!(ceiling.passed_by(usage(99, 51), small));

    let large = usage(75, 40);
    assert!(!ceiling.passed_by(usage(110, 60), large));
    assert!(!ceiling.passed_by(usage(150, 80), large));
    assert!(ceiling.passed_by(usage(151, 60), large));
    assert!(ceiling.passed_by(usage(110, 81), large));
}

// Isolate the allocator hook, counters and store switch from other tests.
fn in_wave_test_process(name: &str) -> bool {
    if std::env::var_os("VLIE_WAVE_TEST").is_some() {
        return true;
    }
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("--exact")
        .arg(format!("waves::tests::{name}"))
        .env("VLIE_WAVE_TEST", "1")
        .env("VLIE_STORE", "0")
        .status()
        .unwrap();
    assert!(status.success());
    false
}

fn item_trees() -> u64 {
    vlie_item_tree::counters::snapshot()
        .into_iter()
        .find(|count| count.name == "item_trees")
        .unwrap()
        .value
}

/// REQ-9897: the cold index releases syntax before it reaches the
/// last file, and the shared queries reuse the declarations.
#[test]
fn cold_start_sweeps_each_full_wave_of_declarations() {
    if !in_wave_test_process("cold_start_sweeps_each_full_wave_of_declarations") {
        return;
    }
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    static SWEEPS: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
    static SWEEP_COUNT: AtomicUsize = AtomicUsize::new(0);
    vlie_runtime::memory::set_purge(|| {
        let index = SWEEP_COUNT.fetch_add(1, Ordering::Relaxed);
        SWEEPS[index].store(item_trees(), Ordering::Relaxed);
    });
    let tmp = tempfile::TempDir::new().unwrap();
    let wave = Waves::CHECK_SIZE.get();
    for i in 0..=2 * wave {
        std::fs::write(
            tmp.path().join(format!("C{i}.java")),
            format!("class C{i} {{}}"),
        )
        .unwrap();
    }
    let (loaded, _) = load(tmp.path(), None, Some(1), None, &mut |_| {}).unwrap();
    assert_eq!(loaded.files_indexed.len(), 2 * wave + 1);
    assert_eq!(SWEEP_COUNT.load(Ordering::Relaxed), SWEEPS.len());
    assert_eq!(
        SWEEPS.each_ref().map(|count| count.load(Ordering::Relaxed)),
        [wave as u64, (2 * wave) as u64]
    );
    assert_eq!(item_trees(), loaded.files_indexed.len() as u64);
}

/// REQ-9897: rebuilding between waves preserves reports and timing
/// attribution without extracting any item tree twice.
#[test]
fn a_check_rebuilt_between_waves_reports_what_an_unrebuilt_one_does() {
    if !in_wave_test_process("a_check_rebuilt_between_waves_reports_what_an_unrebuilt_one_does") {
        return;
    }
    // Use.java alone reads Gate, one major version past javac's.
    // Its compilation warning must survive every later wave.
    let tmp = gate_project(70, 25);
    // A modeled Maven project with ordinary cross-file declarations and
    // errors in several waves, in addition to the classpath warning.
    for (name, source) in [
        (
            "Account",
            "package app; class Account { int balance() { return 1; } }",
        ),
        (
            "Ledger",
            "package app; class Ledger { int total(Account a) { return a.balance(); } }",
        ),
        (
            "Report",
            "package app; class Report { String summary(Ledger l, Account a) { return l.total(a); } }",
        ),
        (
            "Service",
            "package app; class Service { Report report() { return new Report(); } }",
        ),
        (
            "Main",
            "package app; class Main { int run(Service s) { return s.report(); } }",
        ),
    ] {
        std::fs::write(
            tmp.path().join(format!("src/main/java/app/{name}.java")),
            source,
        )
        .unwrap();
    }
    struct Run {
        reported: Vec<String>,
        shape: Vec<(String, usize, usize)>,
        carried: usize,
        usage: vlie_salsa::MemoUsage,
        files: usize,
    }
    let check =
        |ceiling: RebuildCeiling| {
            let (loaded, _) = load(tmp.path(), None, Some(1), None, &mut |_| {}).unwrap();
            let Loaded {
                mut db,
                vfs,
                project_root,
                working_set,
                mut files_indexed,
                jobs,
                memo_budget,
                diet_trees,
                ..
            } = loaded;
            files_indexed.sort_by_key(|&id| !vfs.file_path(id).ends_with("Use.java"));
            let waves = Waves {
                formats: vlie_sync_dispatch::FormatConfigs::default(),
                fixes: false,
                size: NonZeroUsize::new(2).unwrap(),
                store: None,
                costs: None,
                files: &files_indexed,
                memo_budget,
                diet_trees,
                ceiling,
                text: None,
                working_set: &working_set,
            };
            let before = item_trees();
            let (diagnostics, timings) = collect_with_timings_sweeping(
                &mut db,
                &vfs,
                &project_root,
                &files_indexed,
                jobs,
                &waves,
            )
            .unwrap();
            assert!(
                diagnostics
                    .iter()
                    .any(|d| d.diagnostic.kind == DiagnosticKind::ClassFileBigMajorVersion),
                "lost the first wave's class-file warning"
            );
            for name in ["Report.java", "Main.java"] {
                assert!(
                    diagnostics.iter().any(|d| d.path.ends_with(name)
                        && d.diagnostic.kind == DiagnosticKind::TypeMismatch),
                    "lost a cross-file return type error in {name}"
                );
            }
            assert_eq!(
                item_trees(),
                before,
                "the wave loop re-extracted item trees"
            );
            Run {
                reported: diagnostics
                    .iter()
                    .map(|d| {
                        format!(
                            "{} {:?} {:?} {:?} {:?}",
                            d.path.display(),
                            d.diagnostic.kind,
                            d.diagnostic.range,
                            d.diagnostic.args,
                            d.severity
                        )
                    })
                    .collect(),
                shape: timings
                    .iter()
                    .map(|t| (t.path.display().to_string(), t.lines, t.bodies))
                    .collect(),
                carried: files_indexed
                    .iter()
                    .filter_map(|&id| db.lookup_file(id))
                    .filter(|&file| file.persisted(&db).is_some())
                    .count(),
                usage: vlie_salsa::memo_usage(&mut db),
                files: files_indexed.len(),
            }
        };
    let plain = check(RebuildCeiling {
        structs: usize::MAX,
        memos: usize::MAX,
    });
    let rebuilt = check(RebuildCeiling {
        structs: 0,
        memos: 0,
    });
    assert_eq!(plain.files, 6);
    assert!(!plain.reported.is_empty(), "the project reports its errors");
    assert_eq!(rebuilt.reported, plain.reported);
    assert_eq!(rebuilt.shape, plain.shape);
    assert_eq!(
        plain.carried, 0,
        "a check that never rebuilds carries nothing"
    );
    assert_eq!(
        rebuilt.carried, rebuilt.files,
        "every tree survives the rebuild"
    );
    assert!(rebuilt.usage.structs < plain.usage.structs);
    assert!(rebuilt.usage.memos < plain.usage.memos);
}

/// Waves run most expensive file first, and the report still follows the
/// caller's order, with the files' costs unseen, recalled, and through a
/// database rebuild between every wave.
#[test]
fn waves_run_in_cost_order_and_report_in_caller_order() {
    use vlie_analysis::CostLedger;

    let tmp = tempfile::TempDir::new().unwrap();
    // The files grow with their number, so the unseen cost order is the
    // reverse of the caller's.
    let mut texts = Vec::new();
    for i in 0..6 {
        let text = format!(
            "class C{i} {{ int bad() {{ return \"s\"; }} {} }}",
            "int pad() { return 1; } ".repeat(i * 4)
        );
        std::fs::write(tmp.path().join(format!("C{i}.java")), &text).unwrap();
        texts.push(text);
    }
    let store_dir = tempfile::TempDir::new().unwrap();
    let store = vlie_store::Store::shared(store_dir.path()).unwrap();
    let ledger = crate::StoreCosts::new(store).unwrap();
    let rebuild_every_wave = RebuildCeiling {
        structs: 0,
        memos: 0,
    };
    let never_rebuild = RebuildCeiling {
        structs: usize::MAX,
        memos: usize::MAX,
    };
    let check = |costs: Option<&crate::StoreCosts>, ceiling: RebuildCeiling| {
        let (loaded, _) = load(tmp.path(), None, Some(1), None, &mut |_| {}).unwrap();
        let Loaded {
            mut db,
            vfs,
            project_root,
            working_set,
            files_indexed,
            jobs,
            memo_budget,
            diet_trees,
            ..
        } = loaded;
        let waves = Waves {
            formats: vlie_sync_dispatch::FormatConfigs::default(),
            fixes: false,
            size: NonZeroUsize::new(2).unwrap(),
            store: None,
            costs,
            files: &files_indexed,
            memo_budget,
            diet_trees,
            ceiling,
            text: None,
            working_set: &working_set,
        };
        let (diagnostics, timings) = collect_with_timings_sweeping(
            &mut db,
            &vfs,
            &project_root,
            &files_indexed,
            jobs,
            &waves,
        )
        .unwrap();
        let reported: Vec<String> = diagnostics
            .iter()
            .map(|d| {
                format!(
                    "{} {:?} {:?}",
                    d.path.display(),
                    d.diagnostic.kind,
                    d.diagnostic.range
                )
            })
            .collect();
        let paths: Vec<_> = timings.iter().map(|t| t.path.clone()).collect();
        let caller: Vec<_> = files_indexed
            .iter()
            .map(|&id| vfs.file_path(id).to_path_buf())
            .collect();
        assert_eq!(paths, caller, "timings follow the caller's order");
        (reported, paths, db, files_indexed)
    };

    let (plain, plain_paths, db, ids) = check(None, never_rebuild);
    assert_eq!(plain_paths.len(), 6);
    assert!(!plain.is_empty());
    let by_name = |i: usize| {
        ids.iter()
            .position(|&id| {
                db.lookup_file(id).is_some() && {
                    let sf = db.lookup_file(id).unwrap();
                    sf.content(&db).as_ref() == texts[i]
                }
            })
            .unwrap()
    };
    let (rebuilt, _, _, _) = check(None, rebuild_every_wave);
    assert_eq!(rebuilt, plain);

    // Unseen files are ordered by size, largest first.
    let expected_unseen: Vec<usize> = (0..6).rev().map(by_name).collect();
    let units: Vec<_> = ids.iter().filter_map(|&id| db.lookup_file(id)).collect();
    assert_eq!(wave_order(&db, &units, Some(&ledger)), expected_unseen);

    // Recorded costs outrank size: pin C0 the slowest and C5 the fastest.
    let costs: Vec<_> = (0..6)
        .map(|i| {
            (
                vlie_analysis::CostKey::File(vlie_core::ContentHash::of(&texts[i])),
                std::time::Duration::from_millis(100 - 10 * i as u64),
            )
        })
        .collect();
    ledger.record(&costs);
    let expected_recalled: Vec<usize> = (0..6).map(by_name).collect();
    assert_eq!(wave_order(&db, &units, Some(&ledger)), expected_recalled);

    for ceiling in [never_rebuild, rebuild_every_wave] {
        let (costed, costed_paths, _, _) = check(Some(&ledger), ceiling);
        assert_eq!(costed, plain);
        assert_eq!(costed_paths, plain_paths);
    }
}

/// Trigger a pending Salsa cancellation until all snapshots are dropped.
/// Join the writer after dropping them.
fn cancel_pending_write(db: &VlieDatabase) -> std::thread::JoinHandle<()> {
    use salsa::Database;

    let mut writer_db = db.clone();
    let writer = std::thread::spawn(move || writer_db.trigger_cancellation());
    while salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
        db.unwind_if_revision_cancelled();
    }))
    .is_ok()
    {
        std::thread::yield_now();
    }
    writer
}

fn canceled_project() -> (tempfile::TempDir, Loaded) {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("Foo.java"), "class Foo {}").unwrap();
    let (loaded, _) = load(tmp.path(), None, Some(1), None, &mut |_: &str| {}).unwrap();
    (tmp, loaded)
}

#[test]
fn capped_file_collection_never_forces_inference() {
    let tmp = tempfile::TempDir::new().unwrap();
    let text = format!(
        "class A {{ void f() {{ {} }} int bad = true; }}",
        "int x = ; ".repeat(101)
    );
    std::fs::write(tmp.path().join("A.java"), text).unwrap();
    let (mut loaded, _) = load(tmp.path(), None, Some(1), None, &mut |_| {}).unwrap();
    let logs = Arc::new(parking_lot::Mutex::new(None));
    loaded.db = loaded
        .db
        .rebuild_into(VlieDatabase::with_logs(logs.clone()));
    let files = loaded.files_indexed.clone();
    let waves = Waves {
        formats: vlie_sync_dispatch::FormatConfigs::default(),
        fixes: false,
        size: Waves::CHECK_SIZE,
        store: None,
        costs: None,
        files: &files,
        memo_budget: loaded.memo_budget,
        diet_trees: loaded.diet_trees,
        ceiling: RebuildCeiling::CHECK,
        text: None,
        working_set: &loaded.working_set,
    };
    *logs.lock() = Some(Vec::new());
    let (findings, timings) = collect_with_timings_sweeping(
        &mut loaded.db,
        &loaded.vfs,
        &loaded.project_root,
        &files,
        loaded.jobs,
        &waves,
    )
    .unwrap();
    assert!(!findings.is_empty());
    assert!(timings.iter().all(|timing| timing.bodies == 0));
    let session = Session::from_loaded(loaded);
    let session_findings = session.diagnostics(session.files()).unwrap();
    assert!(!session_findings.is_empty());
    assert!(vlie_analysis::class_file_diagnostics(session.database()).is_empty());
    let queries = logs.lock().take().unwrap().join("\n");
    assert!(!queries.contains("inference("), "{queries}");
}

/// Sources shared by two independent Java compilations.
fn shared_fix_project() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    std::fs::create_dir_all(root.join("src/p")).unwrap();
    std::fs::create_dir_all(root.join("src/q")).unwrap();
    std::fs::create_dir(root.join(".vlie")).unwrap();
    std::fs::write(
        root.join("src/p/Single.java"),
        "package p; public class Single {}",
    )
    .unwrap();
    for name in ["Use", "Other"] {
        std::fs::write(
            root.join(format!("src/q/{name}.java")),
            format!("package q; class {name} {{ Single field; }}"),
        )
        .unwrap();
    }
    let model = serde_json::json!({
        "version": 3,
        "model_features": vlie_sync_dispatch::MODEL_FEATURES,
        "build_files": {},
        "module_edges_complete": true,
        "modules": [{
            "id": "app",
            "path": ".",
            "source_roots": [{"path":"src", "kind":"source", "language":"java"}],
            "compilations": [
                {"name":"main", "target_platform":"jvm", "source_roots":["src"],
                 "scopes":["main"], "classpath":[]},
                {"name":"alt", "target_platform":"jvm", "source_roots":["src"],
                 "scopes":["alt"], "classpath":[]}
            ]
        }]
    });
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
    tmp
}

/// A capped compilation view forbids fixes for the physical source even
/// when its complete sibling was reported in a separate, earlier wave.
#[test]
fn capped_compilation_views_suppress_fixes_across_waves() {
    use vlie_salsa::{AvailabilityLevel, Db as _};

    let tmp = shared_fix_project();
    let root = tmp.path();
    // Use a fresh database for each case so parse-budget observations
    // and diagnostics cached by one case never influence the next.
    for capped_index in [None, Some(1), Some(0)] {
        let (mut loaded, _) = load(root, None, Some(1), None, &mut |_| {}).unwrap();
        let use_file = loaded
            .vfs
            .lookup(&loaded.project_root.join("src/q/Use.java"))
            .unwrap();
        let other_file = loaded
            .vfs
            .lookup(&loaded.project_root.join("src/q/Other.java"))
            .unwrap();
        let views = loaded.vfs.ids_of(use_file);
        let other_views = loaded.vfs.ids_of(other_file);
        assert_eq!(views.len(), 2);
        assert_eq!(other_views.len(), 2);
        assert_ne!(
            vlie_salsa::declaring_file(&loaded.db, views[0]),
            vlie_salsa::declaring_file(&loaded.db, views[1])
        );
        let selected = [views[0], views[1], other_views[0], other_views[1]];

        if let Some(index) = capped_index {
            let id = selected[index];
            let unit = loaded.db.lookup_file(id).unwrap();
            loaded.db.full_parse_observations().record(
                id,
                unit.content_hash(&loaded.db),
                std::time::Duration::from_secs(6),
            );
            let report = vlie_analysis::compute_file_diagnostics(
                &loaded.db,
                unit,
                AvailabilityLevel::FullSemantic,
            );
            assert!(report.capped && !report.partial);
        }

        let waves = Waves {
            formats: vlie_sync_dispatch::FormatConfigs::default(),
            fixes: true,
            size: NonZeroUsize::MIN,
            store: None,
            costs: None,
            files: &loaded.files_indexed,
            memo_budget: loaded.memo_budget,
            diet_trees: loaded.diet_trees,
            ceiling: RebuildCeiling::CHECK,
            text: None,
            working_set: &loaded.working_set,
        };
        let mut boundaries = Vec::new();
        let (findings, _) = collect_with_waves::<vlie_analysis::DriverError>(
            &mut loaded.db,
            WaveInput {
                vfs: &loaded.vfs,
                project_root: &loaded.project_root,
                file_ids: &selected,
            },
            loaded.jobs,
            &waves,
            |_, more| {
                boundaries.push(more);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(boundaries, [true, true, true, false]);

        let use_findings: Vec<_> = findings
            .iter()
            .filter(|finding| finding.path.ends_with("Use.java"))
            .collect();
        assert!(
            use_findings
                .iter()
                .any(|finding| { finding.diagnostic.kind == DiagnosticKind::UnresolvedTypeRef }),
            "the complete sibling still reports the unresolved type"
        );
        let has_import_fix = |finding: &FileDiagnostic| {
            finding
                .fixes
                .iter()
                .any(|fix| fix["id"] == "add-import:p.Single")
        };
        if capped_index.is_some() {
            assert!(
                use_findings.iter().all(|finding| finding.fixes.is_empty()),
                "capped view {capped_index:?} must suppress fixes from both waves"
            );
        } else {
            assert!(use_findings.iter().any(|finding| has_import_fix(finding)));
        }
        assert!(
            findings
                .iter()
                .any(|finding| { finding.path.ends_with("Other.java") && has_import_fix(finding) }),
            "an independent physical file must keep its import fix"
        );
    }
}

/// A canceled batch checked nothing, so the collector `vlie check` runs
/// fails with the cancellation instead of returning an empty, clean
/// result (REQ-3227).
#[test]
fn a_canceled_check_batch_is_an_error_not_a_clean_run() {
    let (_tmp, loaded) = canceled_project();
    let Loaded {
        mut db,
        vfs,
        project_root,
        working_set,
        files_indexed: files,
        jobs,
        memo_budget,
        diet_trees,
        ..
    } = loaded;
    let writer = cancel_pending_write(&db);
    let waves = Waves {
        formats: vlie_sync_dispatch::FormatConfigs::default(),
        fixes: false,
        size: Waves::CHECK_SIZE,
        store: None,
        costs: None,
        files: &files,
        memo_budget,
        diet_trees,
        ceiling: RebuildCeiling::CHECK,
        text: None,
        working_set: &working_set,
    };
    let result = collect_with_timings_sweeping(&mut db, &vfs, &project_root, &files, jobs, &waves);
    drop(db);
    writer.join().unwrap();
    assert!(matches!(result, Err(vlie_analysis::DriverError::Cancelled)));
}

/// The session's collector fails the same way on a canceled batch.
#[test]
fn a_canceled_session_batch_is_an_error_not_a_clean_run() {
    let (_tmp, loaded) = canceled_project();
    let session = Session::from_loaded(loaded);
    let writer = cancel_pending_write(session.database());
    let result = session.diagnostics(session.files());
    drop(session);
    writer.join().unwrap();
    assert!(matches!(result, Err(vlie_analysis::DriverError::Cancelled)));
}
