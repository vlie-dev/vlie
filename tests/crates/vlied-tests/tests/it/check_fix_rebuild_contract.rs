// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::ContentHash;

use std::sync::Arc;
use vlie::cli::OutputFormat;
use vlie_ide_code_actions::code_actions::{FixpointOptions, FixpointTarget, run_fixpoint};
use vlie_vfs::Vfs;
use vlied_check::{
    CheckReporting, CheckRequest, CheckScope, Measure, RebuildCeiling, Sources, Waves,
    collect_with_timings_sweeping,
};
use vlied_edit_commands::check_fix::*;
use vlied_engine::WorkspaceSession;

#[test]
fn capped_views_are_incomplete_for_the_fixpoint() {
    let _cache = crate::engine_test_cache();
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(
        tmp.path().join("A.java"),
        format!(
            "class A {{ void f() {{ {} }} }}",
            "int x = ; ".repeat(vlie_parse_queries::MAX_ERRORS_PER_FILE + 1)
        ),
    )
    .unwrap();
    std::fs::write(
        tmp.path().join("B.kt"),
        format!(
            "class B {{ fun f() {{ {} }} }}",
            "val x = ; ".repeat(vlie_parse_queries::MAX_ERRORS_PER_FILE + 1)
        ),
    )
    .unwrap();
    let (loaded, _) = vlied_check::load(tmp.path(), None, Some(1), None, &mut |_| {}).unwrap();
    for name in ["A.java", "B.kt"] {
        let path = Vfs::canonical_path(&tmp.path().join(name));
        let id = loaded.vfs.lookup(&path).unwrap();
        let source = loaded.db.lookup_file(id).unwrap();
        let report = vlie_analysis::compute_file_diagnostics(
            &loaded.db,
            source,
            vlie_salsa::AvailabilityLevel::FullSemantic,
        );
        assert!(report.capped && !report.partial, "{name}");
        assert!(analyzed_fixpoint_view(&loaded.db, id).partial, "{name}");
    }
}

/// A check with fixes keeps its baseline and restores its overlays even
/// when the final diagnostic collection rebuilds the database.
#[test]
fn dry_run_reports_and_restores_overlays_after_rebuild() {
    let _cache = crate::engine_test_cache();
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    let original = "import p.Unused;\nclass C0 {}\n";
    std::fs::write(root.join("C0.java"), original).unwrap();
    std::fs::create_dir(root.join("p")).unwrap();
    std::fs::write(
        root.join("p/Unused.java"),
        "package p; public class Unused {}",
    )
    .unwrap();
    for i in 1..Waves::CHECK_SIZE.get() {
        std::fs::write(root.join(format!("C{i}.kt")), format!("class C{i}")).unwrap();
    }

    let mut session = WorkspaceSession::retained();
    let baseline = Arc::new(vlie_salsa::Baseline::new(root, root));
    session.set_baseline_override(Some(baseline.clone()));
    let prepared = session
        .prepare_with_baseline(
            root,
            vlied_check::LoadOptions {
                config_path: None,
                jobs_flag: Some(2),
                min_severity: None,
                baseline_load: session.baseline_load(),
            },
            Sources::Project,
            &mut |_| {},
        )
        .unwrap();
    let loaded = prepared.loaded;
    loaded.pending_persist.join();
    loaded.store = None;
    let file = loaded.vfs.lookup(&root.join("C0.java")).unwrap();

    // The final check runs on the fixpoint's draft. Seed pressure on that
    // database, since the owner's interned values do not enter a cold draft.
    let owner_trees: Vec<_> = loaded
        .files_indexed
        .iter()
        .map(|&id| {
            loaded
                .db
                .lookup_file(id)
                .unwrap()
                .persisted(&loaded.db)
                .is_some()
        })
        .collect();
    let mut draft = None;
    let fixpoint = run_fixpoint(
        &loaded.db,
        &mut draft,
        &[FixpointTarget {
            views: vec![file],
            format: vlie_formatter::FormatOptions::default(),
        }],
        &FixpointOptions::default(),
        analyzed_fixpoint_view,
    );
    assert_eq!(fixpoint.fixed_count, 1);
    let mut draft = draft.expect("the accepted fix creates a draft");
    vlied_check::waves::seed_rebuild_pressure(draft.database());
    let waves = Waves {
        formats: vlie_sync_dispatch::FormatConfigs::default(),
        actions: None,
        size: Waves::CHECK_SIZE,
        store: None,
        costs: None,
        files: &loaded.files_indexed,
        memo_budget: loaded.memo_budget,
        diet_trees: loaded.diet_trees,
        ceiling: RebuildCeiling::CHECK,
        text: None,
        working_set: &loaded.working_set,
    };
    let (rebuilt_diagnostics, rebuilt_timings) = collect_with_timings_sweeping(
        draft.database_mut(),
        &loaded.vfs,
        &loaded.project_root,
        &loaded.files_indexed,
        loaded.jobs,
        &waves,
    )
    .unwrap();
    let db = draft.database();
    assert!(
        loaded
            .files_indexed
            .iter()
            .filter(|&&id| id != file)
            .all(|&id| db.lookup_file(id).unwrap().persisted(db).is_some()),
        "the final check must have carried the unchanged item trees across a draft rebuild"
    );
    assert_eq!(
        db.lookup_file(file).unwrap().content(db),
        &fixpoint.changed_files[0].final_text,
        "the rebuild keeps the accepted trial text"
    );
    assert_eq!(
        vlied_check::installed_diagnostics_config(db).baseline(db),
        Some(baseline.clone())
    );
    drop(draft);

    let dry = session
        .check_fix(
            CheckRequest {
                project_dir: root,
                config_path: None,
                jobs_flag: Some(2),
                scope: CheckScope::WorkingSet,
                min_severity: None,
                reporting: CheckReporting {
                    strict: false,
                    measure: Measure::default(),
                    format: OutputFormat::Compact,
                },
            },
            CheckFixOptions {
                dry_run: true,
                include: &["C0.java".into()],
                exclude: &[],
                allow_dirty: false,
            },
            |_| {},
        )
        .unwrap();
    assert!(dry.check.timings.warm);
    assert_eq!(dry.check.file_timings.len(), Waves::CHECK_SIZE.get() + 1);
    assert_eq!(dry.check.baseline, Some(baseline));
    assert_eq!(dry.fixed_count, 1);
    assert!(dry.diff.contains("-import p.Unused;"));
    assert_eq!(dry.check.file_timings.len(), rebuilt_timings.len());
    let findings = |diagnostics: &[vlied_output::FileDiagnostic]| {
        let mut findings: Vec<_> = diagnostics
            .iter()
            .map(|d| format!("{:?} {:?} {:?}", d.path, d.diagnostic, d.severity))
            .collect();
        findings.sort();
        findings
    };
    assert_eq!(
        findings(&dry.check.diagnostics),
        findings(&rebuilt_diagnostics)
    );
    let loaded = session.loaded().unwrap();
    let source = loaded.db.lookup_file(file).unwrap();
    assert_eq!(source.content(&loaded.db).as_ref(), original);
    assert_eq!(source.content_hash(&loaded.db), ContentHash::of(original));
    assert_eq!(
        std::fs::read_to_string(root.join("C0.java")).unwrap(),
        original,
    );
    assert_eq!(
        loaded
            .files_indexed
            .iter()
            .map(|&id| {
                loaded
                    .db
                    .lookup_file(id)
                    .unwrap()
                    .persisted(&loaded.db)
                    .is_some()
            })
            .collect::<Vec<_>>(),
        owner_trees,
        "the draft rebuild leaves the owner's item-tree inputs intact"
    );
}
