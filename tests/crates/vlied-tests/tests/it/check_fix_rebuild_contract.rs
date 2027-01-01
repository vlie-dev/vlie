// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::ContentHash;

use std::sync::Arc;
use vlie::cli::OutputFormat;
use vlie_vfs::Vfs;
use vlied_edit_commands::{check_fix::*};
use vlied_engine::{WorkspaceSession};
use vlied_check::{Measure, CheckScope, CheckReporting, CheckRequest, Sources, Waves};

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
        .prepare(root, None, Some(2), None, Sources::Project, &mut |_| {})
        .unwrap();
    let loaded = prepared.loaded;
    loaded.store = None;
    let file = loaded.vfs.lookup(&root.join("C0.java")).unwrap();
    vlied_check::waves::seed_rebuild_pressure(&loaded.db);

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
    let loaded = session.loaded().unwrap();
    let source = loaded.db.lookup_file(file).unwrap();
    assert_eq!(source.content(&loaded.db).as_ref(), original);
    assert_eq!(source.content_hash(&loaded.db), ContentHash::of(original));
    assert_eq!(
        std::fs::read_to_string(root.join("C0.java")).unwrap(),
        original,
    );
    assert!(
        loaded
            .files_indexed
            .iter()
            .filter(|&&id| id != file)
            .all(|&id| {
                loaded
                    .db
                    .lookup_file(id)
                    .unwrap()
                    .persisted(&loaded.db)
                    .is_some()
            }),
        "the final check must have carried the unchanged item trees across a rebuild"
    );
}
