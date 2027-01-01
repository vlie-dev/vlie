// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::num::NonZeroUsize;
use std::sync::Arc;
use vlie_salsa::VlieDatabase;
use vlied_engine::{waves::*, Session};
use vlied_engine::load::{Loaded, load};

/// Waves run most expensive file first, and the report still follows the
/// caller's order, with the files' costs unseen, recalled, and through a
/// database rebuild between every wave.
#[test]
fn waves_run_in_cost_order_and_report_in_caller_order() {
    let _cache = crate::engine_test_cache();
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
    let ledger = vlied_engine::StoreCosts::new(store).unwrap();
    let rebuild_every_wave = RebuildCeiling {
        structs: 0,
        memos: 0,
    };
    let never_rebuild = RebuildCeiling {
        structs: usize::MAX,
        memos: usize::MAX,
    };
    let check = |costs: Option<&vlied_engine::StoreCosts>, ceiling: RebuildCeiling| {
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

#[test]
fn capped_file_collection_never_forces_inference() {
    let _cache = crate::engine_test_cache();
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
