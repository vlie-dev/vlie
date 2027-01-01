// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use vlie::cli::OutputFormat;
use vlie_diagnostics::DiagnosticKind;

use vlied_check::check::*;
use vlied_engine::WorkspaceSession;
use vlied_check::{CheckScope, Sources, Waves};
use vlied_check::waves::seed_rebuild_pressure;
use vlied_check::load::load;

#[test]
fn oracle_types_read_the_loaded_workspace() {
    let _cache = crate::engine_test_cache();
    use vlie_core::type_record::{SemanticShape, TypeRecord, TypeRole};
    let dir = tempfile::TempDir::new().unwrap();
    let java = dir.path().join("Types.java");
    let kotlin = dir.path().join("Types.kt");
    std::fs::write(&java, "class JavaTypes { long one() { return 1L; } }").unwrap();
    std::fs::write(&kotlin, "fun one() = 1\n").unwrap();
    let (loaded, _) = load(dir.path(), None, Some(1), None, &mut |_| {}).unwrap();
    let output = dir.path().join("inferred-types.json");
    write_oracle_type_records(&loaded.db, &loaded.vfs, &loaded.files_indexed, &output).unwrap();
    let records: Vec<TypeRecord> = serde_json::from_slice(&std::fs::read(output).unwrap()).unwrap();
    assert!(
        records
            .iter()
            .any(|record| record.range.file.ends_with("Types.java")
                && record.role == TypeRole::Expression
                && matches!(&record.ty.shape, SemanticShape::Primitive { name } if name == "long"))
    );
    assert!(records.iter().any(
        |record| record.range.file.ends_with("Types.kt") && record.role == TypeRole::Expression
    ));

    let mut reversed = loaded.files_indexed.clone();
    reversed.reverse();
    let output = dir.path().join("reversed-types.json");
    write_oracle_type_records(&loaded.db, &loaded.vfs, &reversed, &output).unwrap();
    let reversed_records: Vec<TypeRecord> =
        serde_json::from_slice(&std::fs::read(&output).unwrap()).unwrap();
    let expected: Vec<_> = reversed
        .iter()
        .flat_map(|&id| {
            let path = loaded.vfs.file_path(id).display().to_string();
            records
                .iter()
                .filter(move |r| r.range.file == path)
                .cloned()
        })
        .collect();
    assert_eq!(reversed_records, expected);

    write_oracle_type_records(&loaded.db, &loaded.vfs, &[], &output).unwrap();
    assert_eq!(std::fs::read(output).unwrap(), b"[]");

    struct ClosedWriter;
    impl std::io::Write for ClosedWriter {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let requested = std::cell::Cell::new(0);
    let stream = records
        .into_iter()
        .inspect(|_| requested.set(requested.get() + 1));
    assert!(write_type_records(ClosedWriter, stream).is_err());
    assert_eq!(requested.get(), 0, "records collected after output failure");
}

/// REQ-9897: reporting after a between-wave rebuild reads the current
/// database's inputs, including the diagnostic baseline.
#[test]
fn run_check_reports_with_rebuilt_inputs() {
    let _cache = crate::engine_test_cache();
    use salsa::Setter as _;
    use vlie_salsa::{CompletionStats, ExternalDiagnostics};


    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    let file_count = Waves::CHECK_SIZE.get() + 1;
    for i in 0..file_count {
        let (extension, text) = if i % 2 == 0 {
            ("java", format!("class C{i} {{}}"))
        } else {
            ("kt", format!("class C{i}"))
        };
        std::fs::write(root.join(format!("C{i}.{extension}")), text).unwrap();
    }
    let (mut loaded, load_timings) = load(root, None, Some(2), None, &mut |_| {}).unwrap();
    assert_eq!(loaded.files_indexed.len(), file_count);
    loaded.pending_persist.join();
    loaded.store = None;

    let baseline = Arc::new(vlie_salsa::Baseline::new(root, root));
    let db = &mut loaded.db;
    db.diagnostics_config()
        .unwrap()
        .set_baseline(db)
        .to(Some(baseline.clone()));
    // Install the inputs that an ordinary check need not populate, too.
    db.set_completion_stats(CompletionStats::new(db, Arc::default()));
    db.set_external_diagnostics(ExternalDiagnostics::new(db, Arc::from([]), Arc::from([])));

    // Read a value from every singleton using handles obtained from the
    // database being read. The snapshot contains only owned data.
    let inputs = |db: &vlie_salsa::VlieDatabase| {
        (
            (
                db.classpath().unwrap().jars(db).clone(),
                db.workspace_handle().unwrap().files(db).clone(),
                db.language_versions().unwrap().default(db),
                db.module_assignments().unwrap().by_file(db).clone(),
                db.file_compilations().unwrap().by_file(db).clone(),
                db.completion_stats().unwrap().counts(db).clone(),
                db.classpath_completeness().unwrap().incomplete(db).clone(),
            ),
            (
                db.default_build().unwrap().unbuilt(db).clone(),
                db.module_placements().unwrap().by_file(db).clone(),
                db.source_paths().unwrap().by_module(db).clone(),
                db.compiler_options().unwrap().default(db).clone(),
                db.external_diagnostics().unwrap().entries(db).clone(),
                db.diagnostics_configs()
                    .iter()
                    .map(|(root, config)| (root.clone(), config.baseline(db)))
                    .collect::<Vec<_>>(),
                db.active_extensions().clone(),
                db.extension_config_files().unwrap().root(db).clone(),
                db.rename_options(),
                db.extract_local_options(),
            ),
        )
    };
    let before = inputs(db);

    seed_rebuild_pressure(db);

    let outcome = run_loaded_check(
        &mut loaded,
        LoadedCheckContext {
            actions: None,
            project_dir: root,
            config_path: None,
            scope: CheckScope::WorkingSet,
            reporting: CheckReporting {
                strict: false,
                measure: Measure::default(),
                format: OutputFormat::Compact,
            },
            load_timings: &load_timings,
            warm: false,
            cancellation: None,
            work_before: &vlie_analysis::counters::work_counts(),
            checks_before: &check_snapshot(),
            fallback_sources: Vec::new(),
            selected: None,
        },
    )
    .unwrap();
    assert_eq!(outcome.file_timings.len(), file_count);
    assert_eq!(outcome.baseline, Some(baseline));
    assert_eq!(inputs(&loaded.db), before);
    assert!(
        loaded.files_indexed.iter().all(|&id| {
            loaded
                .db
                .lookup_file(id)
                .unwrap()
                .persisted(&loaded.db)
                .is_some()
        }),
        "the check must have carried the item trees across a rebuild"
    );
}

/// A normal modeled Java project with a dependency and cross-file type
/// checking also finishes a multi-wave CLI check after reclaiming storage.
#[test]
fn run_check_reports_modeled_java_project_across_waves() {
    let _cache = crate::engine_test_cache();
    let tmp = vlied_tests::gate_project(61, 25);
    let root = tmp.path();
    let sources = root.join("src/main/java/app");
    std::fs::write(
        sources.join("Account.java"),
        "package app; class Account { int balance() { return 1; } }",
    )
    .unwrap();
    std::fs::write(
        sources.join("Report.java"),
        "package app; class Report { String summary(Account a) { return a.balance(); } }",
    )
    .unwrap();
    let file_count = Waves::CHECK_SIZE.get() + 1;
    for i in 3..file_count {
        std::fs::write(
            sources.join(format!("C{i}.java")),
            format!("package app; class C{i} {{}}"),
        )
        .unwrap();
    }

    let mut session = WorkspaceSession::retained();
    let baseline = Arc::new(vlie_salsa::Baseline::new(root, root));
    session.set_baseline_override(Some(baseline.clone()));
    let loaded = session
        .prepare(root, None, Some(2), None, Sources::Project, &mut |_| {})
        .unwrap()
        .loaded;
    assert_eq!(loaded.files_indexed.len(), file_count);
    loaded.store = None;
    seed_rebuild_pressure(&loaded.db);
    let outcome = session
        .check(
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
            |_| {},
        )
        .unwrap();
    assert_eq!(outcome.file_timings.len(), file_count);
    assert_eq!(outcome.baseline, Some(baseline));
    assert!(
        outcome
            .diagnostics
            .iter()
            .any(|d| d.path.ends_with("Report.java")
                && d.diagnostic.kind == DiagnosticKind::TypeMismatch)
    );
    assert!(
        !outcome
            .diagnostics
            .iter()
            .any(|d| d.path.ends_with("Use.java")
                && d.diagnostic.kind == DiagnosticKind::UnresolvedImport)
    );
    let loaded = session.loaded().unwrap();
    assert!(loaded.files_indexed.iter().all(|&id| {
        loaded
            .db
            .lookup_file(id)
            .unwrap()
            .persisted(&loaded.db)
            .is_some()
    }));
}
