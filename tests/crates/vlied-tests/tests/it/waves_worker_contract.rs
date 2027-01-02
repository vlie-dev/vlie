// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API contract tests for `vlied_check::{waves, store_costs, worker_client}`
//! covering severity promotion detection, ceiling overflow safety, wave ordering,
//! wave callback errors, store cost boundaries, and worker IPC failure paths.

use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use vlie_analysis::{CostKey, CostLedger};
use vlie_core::{ContentHash, FileId};
use vlie_diagnostics::DiagnosticKind;
use vlie_ipc::Endpoint;
use vlie_salsa::MemoUsage;
use vlie_store::Store;
use vlie_test_mocks::TestDb;
use vlied_check::load::load;
use vlied_check::store_costs::StoreCosts;
use vlied_check::waves::{
    RebuildCeiling, WaveInput, Waves, collect_with_waves, promotes_non_error_to_error, wave_order,
};
use vlied_check::worker_client::{
    buffer_paths, editor_buffers, worker_editor_buffers, worker_text_sources,
};

#[test]
fn waves_promotion_ceiling_and_store_costs_handle_all_boundaries() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("A.java"), "class A {}\n").expect("write");

    // 1. `promotes_non_error_to_error`: default is false; each of the 5 promotion paths flips true.
    let (loaded_default, _) = load(dir.path(), None, Some(1), None, &mut |_| {}).expect("load");
    let default_cfg = vlied_check::installed_diagnostics_config(&loaded_default.db);
    assert!(!promotes_non_error_to_error(
        &loaded_default.db,
        default_cfg
    ));

    // (a) `[lint] severity = "error"`
    let cfg_default_err = dir.path().join("default_err.toml");
    std::fs::write(&cfg_default_err, "[lint]\nseverity = \"error\"\n").expect("write");
    let (l1, _) = load(
        dir.path(),
        Some(&cfg_default_err),
        Some(1),
        None,
        &mut |_| {},
    )
    .expect("l1");
    assert!(promotes_non_error_to_error(
        &l1.db,
        vlied_check::installed_diagnostics_config(&l1.db)
    ));

    // (b) single rule severity override to error
    let cfg_rule = dir.path().join("rule_err.toml");
    std::fs::write(
        &cfg_rule,
        format!(
            "[lint.rules]\n{} = \"error\"\n",
            DiagnosticKind::UnusedImport.code()
        ),
    )
    .expect("write");
    let (l2, _) = load(dir.path(), Some(&cfg_rule), Some(1), None, &mut |_| {}).expect("l2");
    assert!(promotes_non_error_to_error(
        &l2.db,
        vlied_check::installed_diagnostics_config(&l2.db)
    ));

    // (c) category override to error
    let cfg_cat = dir.path().join("cat_err.toml");
    std::fs::write(&cfg_cat, "[lint.categories]\nperformance = \"error\"\n").expect("write");
    let (l3, _) = load(dir.path(), Some(&cfg_cat), Some(1), None, &mut |_| {}).expect("l3");
    assert!(promotes_non_error_to_error(
        &l3.db,
        vlied_check::installed_diagnostics_config(&l3.db)
    ));

    // (d) group override to error
    let cfg_grp = dir.path().join("grp_err.toml");
    std::fs::write(&cfg_grp, "[lint.groups]\nsecurity = \"error\"\n").expect("write");
    let (l4, _) = load(dir.path(), Some(&cfg_grp), Some(1), None, &mut |_| {}).expect("l4");
    assert!(promotes_non_error_to_error(
        &l4.db,
        vlied_check::installed_diagnostics_config(&l4.db)
    ));

    // (e) path_lints override setting error
    let cfg_path = dir.path().join("path_err.toml");
    std::fs::write(
        &cfg_path,
        format!(
            "[[lint.overrides]]\nfiles = [\"*.java\"]\n[lint.overrides.rules]\n{} = \"error\"\n",
            DiagnosticKind::UnusedImport.code()
        ),
    )
    .expect("write");
    let (l5, _) = load(dir.path(), Some(&cfg_path), Some(1), None, &mut |_| {}).expect("l5");
    assert!(promotes_non_error_to_error(
        &l5.db,
        vlied_check::installed_diagnostics_config(&l5.db)
    ));

    // Non-error override (hint) must stay false.
    let cfg_warn = dir.path().join("warn_only.toml");
    std::fs::write(
        &cfg_warn,
        format!(
            "[lint.rules]\n{} = \"hint\"\n",
            DiagnosticKind::UnusedImport.code()
        ),
    )
    .expect("write");
    let (l6, _) = load(dir.path(), Some(&cfg_warn), Some(1), None, &mut |_| {}).expect("l6");
    assert!(!promotes_non_error_to_error(
        &l6.db,
        vlied_check::installed_diagnostics_config(&l6.db)
    ));

    // 2. `RebuildCeiling::passed_by` saturates cleanly near `usize::MAX`.
    let ceiling = RebuildCeiling {
        structs: 10,
        memos: 10,
    };
    let huge_base = MemoUsage {
        structs: usize::MAX / 2 + 5,
        memos: usize::MAX / 2 + 5,
        ..MemoUsage::default()
    };
    let max_usage = MemoUsage {
        structs: usize::MAX,
        memos: usize::MAX,
        ..MemoUsage::default()
    };
    assert!(!ceiling.passed_by(max_usage, huge_base));
    assert!(ceiling.passed_by(
        MemoUsage {
            structs: 21,
            memos: 0,
            ..MemoUsage::default()
        },
        MemoUsage {
            structs: 10,
            memos: 0,
            ..MemoUsage::default()
        }
    ));

    // 3. `wave_order` with `costs: None` returns identity indices; empty units returns empty.
    let mut db = TestDb::new();
    let (sf0, _) = db.add_java("class A {}");
    let (sf1, _) = db.add_java("class B {}");
    db.seal_workspace();
    assert_eq!(wave_order(db.db(), &[], None), Vec::<usize>::new());
    assert_eq!(wave_order(db.db(), &[sf0, sf1], None), vec![0, 1]);

    // 4. `StoreCosts`: empty recall/record, huge duration saturation, and corrupted 4-byte entry.
    let store_dir = tempfile::tempdir().expect("store dir");
    let store = Store::shared(store_dir.path()).expect("open store");
    let costs = StoreCosts::new(Arc::clone(&store)).expect("StoreCosts::new");
    assert!(costs.recall(&[]).is_empty());
    costs.record(&[]);

    let key = CostKey::File(ContentHash::of("huge"));
    let huge_dur = Duration::from_secs(u64::MAX);
    costs.record(&[(key, huge_dur)]);
    let recalled = costs.recall(&[key]);
    assert_eq!(recalled, vec![Some(Duration::from_nanos(u64::MAX))]);

    // Write a truncated 4-byte value directly into Table::BodyCost; recall must return None cleanly.
    let bad_key = CostKey::File(ContentHash::of("bad"));
    store
        .write(|wtxn| {
            wtxn.put(
                vlie_store::Table::BodyCost,
                &bad_key.to_bytes(),
                &[1, 2, 3, 4],
            )
        })
        .expect("put bad bytes");
    assert_eq!(costs.recall(&[bad_key]), vec![None]);
}

#[test]
fn collect_with_waves_handles_empty_files_unknown_ids_and_callback_errors() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("A.java"), "class A {}\n").expect("write A");
    std::fs::write(dir.path().join("B.java"), "class B {}\n").expect("write B");

    let (mut loaded, _) = load(dir.path(), None, Some(1), None, &mut |_| {}).expect("load");
    let formats = vlie_sync_dispatch::FormatConfigs::default();

    // 1. Empty `file_ids` runs 0 waves and succeeds cleanly.
    let waves = Waves {
        formats,
        actions: None,
        size: NonZeroUsize::new(1).unwrap(),
        store: None,
        costs: None,
        files: &loaded.files_indexed,
        memo_budget: loaded.memo_budget,
        diet_trees: loaded.diet_trees,
        ceiling: RebuildCeiling::CHECK,
        text: None,
        working_set: &loaded.working_set,
    };
    let mut cb_calls = 0usize;
    let (empty_diags, empty_timings) = collect_with_waves::<vlie_analysis::DriverError>(
        &mut loaded.db,
        WaveInput {
            vfs: &loaded.vfs,
            project_root: &loaded.project_root,
            file_ids: &[],
        },
        loaded.jobs,
        &waves,
        |_db, _more| {
            cb_calls += 1;
            Ok(())
        },
    )
    .expect("empty waves");
    assert_eq!(cb_calls, 0);
    assert!(
        empty_diags.iter().all(|d| !d.path.ends_with(".java")),
        "no per-file diagnostics expected for empty file_ids"
    );
    assert!(empty_timings.is_empty());

    // 2. Unknown FileIds are skipped cleanly while valid ones are analyzed.
    let mut mixed_ids = vec![FileId::new(99_999)];
    mixed_ids.extend_from_slice(&loaded.files_indexed);
    let (_mixed_diags, mixed_timings) = collect_with_waves::<vlie_analysis::DriverError>(
        &mut loaded.db,
        WaveInput {
            vfs: &loaded.vfs,
            project_root: &loaded.project_root,
            file_ids: &mixed_ids,
        },
        loaded.jobs,
        &waves,
        |_db, _more| Ok(()),
    )
    .expect("mixed waves");
    assert_eq!(mixed_timings.len(), 2);

    // 3. `next_wave` callback returning Err stops before the next wave and propagates the error.
    let err_res = collect_with_waves::<vlie_analysis::DriverError>(
        &mut loaded.db,
        WaveInput {
            vfs: &loaded.vfs,
            project_root: &loaded.project_root,
            file_ids: &loaded.files_indexed,
        },
        loaded.jobs,
        &waves,
        |_db, _more| Err(vlie_analysis::DriverError::Cancelled),
    );
    assert!(matches!(
        err_res,
        Err(vlie_analysis::DriverError::Cancelled)
    ));
}

#[test]
fn worker_client_handles_none_pid_unconnected_endpoint_and_bad_replies() {
    #[cfg(unix)]
    let dir = {
        use std::os::unix::fs::PermissionsExt as _;
        tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in(Path::new("/tmp").canonicalize().unwrap())
            .unwrap()
    };
    #[cfg(not(unix))]
    let dir = tempfile::tempdir().unwrap();

    // 1. `None` daemon pid short-circuits to empty without any IPC.
    assert!(
        worker_text_sources(None, dir.path())
            .expect("none pid")
            .is_empty()
    );
    assert!(
        worker_editor_buffers(None, dir.path())
            .expect("none pid")
            .is_empty()
    );

    // 2. Unbound endpoint fails cleanly with an error.
    let unbound = Endpoint::in_directory("unbound-worker", &dir.path().canonicalize().unwrap())
        .expect("endpoint");
    assert!(buffer_paths(&unbound, 1, dir.path()).is_err());
    assert!(editor_buffers(&unbound, 1, dir.path()).is_err());

    // 3. Server replying with corrupt payload or wrong reply kind returns an error.
    let endpoint = Endpoint::in_directory("bad-reply-worker", &dir.path().canonicalize().unwrap())
        .expect("endpoint");
    endpoint.create_run_dir().expect("run dir");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let listener = runtime.block_on(async { endpoint.bind().expect("bind") });

    std::thread::scope(|scope| {
        let server = scope.spawn(move || {
            runtime.block_on(async {
                // Connection 1: corrupt JSON Response payload
                if let Ok(conn) = listener.accept().await
                    && let Ok(mut ch) = conn.handshake().await
                    && let Ok(Some(vlie_ipc::Message::Request { id, .. })) = ch.receive().await
                {
                    let _ = ch
                        .send(&vlie_ipc::Message::Response {
                            id,
                            payload: b"{corrupt".to_vec(),
                        })
                        .await;
                }
                // Connection 2: wrong message kind (Progress instead of Response)
                if let Ok(conn) = listener.accept().await
                    && let Ok(mut ch) = conn.handshake().await
                    && let Ok(Some(vlie_ipc::Message::Request { id, .. })) = ch.receive().await
                {
                    let _ = ch
                        .send(&vlie_ipc::Message::Progress {
                            id,
                            payload: Vec::new(),
                        })
                        .await;
                }
                let _ = listener.close();
            });
        });

        let err1 = buffer_paths(&endpoint, 1, dir.path()).expect_err("corrupt payload");
        assert!(!err1.is_empty());
        let err2 = editor_buffers(&endpoint, 1, dir.path()).expect_err("wrong message kind");
        assert!(err2.contains("did not answer"), "{err2}");
        server.join().expect("server joined");
    });
}
