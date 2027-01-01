// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::sync::Arc;

use vlie::cli::OutputFormat;
use vlie_diagnostics::{DiagnosticKind, Severity};

use super::*;
use crate::{open_store, version};

fn sample_check_timings(jobs: usize) -> CheckTimings {
    use std::time::Duration;

    CheckTimings {
        warm: false,
        workspace_bootstrap: Duration::ZERO,
        classpath_bootstrap: Duration::ZERO,
        analysis: Duration::from_secs(5),
        classpath_prefetch: Duration::ZERO,
        classpath_prefetch_joined: false,
        jobs,
        shared_warmup: Duration::ZERO,
        stub_decode: Duration::from_secs(2),
    }
}

#[test]
fn file_analysis_serial_subtracts_decode_and_saturates() {
    use std::time::Duration;

    let mut timings = sample_check_timings(1);
    assert_eq!(timings.file_analysis(), Duration::from_secs(3));
    timings.stub_decode = timings.analysis;
    assert_eq!(timings.file_analysis(), Duration::ZERO);
    timings.stub_decode += Duration::from_secs(1);
    assert_eq!(timings.file_analysis(), Duration::ZERO);
}

#[test]
fn file_analysis_parallel_preserves_wall_time() {
    use std::time::Duration;

    for jobs in [2, 16] {
        let mut timings = sample_check_timings(jobs);
        assert_eq!(timings.file_analysis(), timings.analysis);
        timings.stub_decode = Duration::from_secs(20);
        assert_eq!(timings.file_analysis(), timings.analysis);
        let stats = SourceStats {
            lines: 100,
            ..SourceStats::default()
        };
        assert_eq!(stats.lines_per_second(timings.file_analysis()), 20.0);
    }
}

#[test]
fn version_follows_semver() {
    let v = version();
    let parts: Vec<&str> = v.split('-').next().unwrap().split('.').collect();
    assert_eq!(parts.len(), 3, "version must have 3 numeric components");
    for part in &parts {
        part.parse::<u32>()
            .expect("version component must be numeric");
    }
}

#[test]
fn run_check_indexes_files_and_reports_syntax_errors() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("Good.java"), "class Good {}").unwrap();
    std::fs::write(tmp.path().join("Bad.java"), "class Bad {").unwrap();

    let outcome = run_check(tmp.path(), None, Some(1)).unwrap();

    assert_eq!(outcome.files_indexed, 2);
    assert!(
        outcome
            .diagnostics
            .iter()
            .any(|d| d.path.ends_with("Bad.java")),
        "expected a diagnostic for the malformed file"
    );
}

#[test]
fn oracle_types_read_the_loaded_workspace() {
    use vlie_core::type_record::{SemanticShape, TypeRecord, TypeRole};
    let dir = tempfile::TempDir::new().unwrap();
    let java = dir.path().join("Types.java");
    let kotlin = dir.path().join("Types.kt");
    std::fs::write(&java, "class JavaTypes { long one() { return 1L; } }").unwrap();
    std::fs::write(&kotlin, "fun one() = 1\n").unwrap();
    let (loaded, _) = crate::load::load(dir.path(), None, Some(1), None, &mut |_| {}).unwrap();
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
    use salsa::Setter as _;
    use vlie_salsa::{CompletionStats, ExternalDiagnostics};

    use crate::load::load;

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

    crate::waves::seed_rebuild_pressure(db);

    let outcome = run_loaded_check(
        &mut loaded,
        LoadedCheckContext {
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
    let tmp = super::toolchain_tests::gate_project(61, 25);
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
    crate::waves::seed_rebuild_pressure(&loaded.db);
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

/// A large shared index raises the next rebuild threshold independently
/// for structs and memos (REQ-9897).

#[test]
fn run_check_labels_a_diagnostic_only_one_target_reports() {
    let tmp = tempfile::TempDir::new().unwrap();
    for dir in ["commonMain", "jvmMain", "jsMain"] {
        std::fs::create_dir_all(tmp.path().join(format!("src/{dir}/java"))).unwrap();
    }
    std::fs::write(
        tmp.path().join("src/commonMain/java/Common.java"),
        "package app;\nimport com.example.Gate;\nclass Common { Gate gate; }\n",
    )
    .unwrap();
    let jar = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/crates/vlie-binary-library-tests/tests/fixtures/java-fixtures.jar");
    let root = |dir: &str| {
        format!(r#"{{"path": "src/{dir}/java", "kind": "source", "language": "java"}}"#)
    };
    let model = format!(
        r#"{{
  "version": 2,
  "build_system": "gradle",
  "modules": [{{
"id": ":kmp",
"source_roots": [{}, {}, {}],
"dependencies": [{{
  "id": "fixtures", "group": "g", "artifact": "fixtures", "version": "1",
  "path": "{}", "scope": "jvm"
}}],
"compilations": [
  {{"name": "jvmMain", "source_roots": ["src/commonMain/java", "src/jvmMain/java"], "scopes": ["jvm"]}},
  {{"name": "jsMain", "source_roots": ["src/commonMain/java", "src/jsMain/java"], "scopes": ["js"]}}
]
  }}]
}}"#,
        root("commonMain"),
        root("jvmMain"),
        root("jsMain"),
        jar.display()
    );
    std::fs::create_dir_all(tmp.path().join(".vlie")).unwrap();
    std::fs::write(tmp.path().join(".vlie/project.json"), model).unwrap();

    let outcome = run_check(tmp.path(), None, Some(1)).unwrap();
    let common: Vec<&FileDiagnostic> = outcome
        .diagnostics
        .iter()
        .filter(|d| d.path.ends_with("Common.java"))
        .collect();
    let seen: Vec<(&str, &[String])> = common
        .iter()
        .map(|d| (d.diagnostic.code(), d.compilations.as_slice()))
        .collect();
    let unresolved: Vec<&FileDiagnostic> = common
        .iter()
        .copied()
        .filter(|d| d.diagnostic.kind == DiagnosticKind::UnresolvedImport)
        .collect();
    assert_eq!(unresolved.len(), 1, "got {seen:?}");
    assert_eq!(unresolved[0].compilations, ["jsMain"]);
    assert!(
        common.iter().all(|d| d.compilations != ["jvmMain"]),
        "the jvmMain view resolves the import, got {seen:?}"
    );
}

/// The bytes of an empty public class `com.example.Gate` of class-file
/// major version `major`. An unused constant as long as `major` gives
/// each version its own size, so the stub cache, which fingerprints a
/// class directory by its files' names, sizes and times, never serves one

#[test]
fn run_check_reads_lint_rules_from_vlie_toml() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("Foo.java"), "class Foo {}").unwrap();
    std::fs::write(
        tmp.path().join(".vlie.toml"),
        "[project]\njava_version = 21\n",
    )
    .unwrap();

    let outcome = run_check(tmp.path(), None, Some(1)).unwrap();
    assert_eq!(outcome.files_indexed, 1);
}

/// A generated file reports its compilation errors always and its
/// configurable diagnostics only where `[lint].generated` is on, as a
/// hand-written file reports them, in the same run.
#[test]
fn run_check_reports_generated_files_errors_and_lints_only_on_request() {
    let tmp = tempfile::TempDir::new().unwrap();
    let write = |rel: &str, text: &str| {
        let path = tmp.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "src/p/Helper.java",
        "package p;\n\npublic class Helper {}\n",
    );
    // The two differ, as byte-identical files are one indexed file.
    let unused = |class: &str| format!("package q;\n\nimport p.Helper;\n\nclass {class} {{}}\n");
    write("src/q/Written.java", &unused("Written"));
    write(
        "target/generated-sources/annotations/q/Emitted.java",
        &unused("Emitted"),
    );
    write(
        "target/generated-sources/annotations/q/Broken.java",
        "package q;\n\nclass Broken {\n    int field = ;\n}\n",
    );
    let reported = |toml: &str| {
        std::fs::write(tmp.path().join(".vlie.toml"), toml).unwrap();
        let outcome = run_check(tmp.path(), None, Some(1)).unwrap();
        let mut found: Vec<(String, Severity)> = outcome
            .diagnostics
            .iter()
            .map(|d| {
                let file = d.path.file_stem().unwrap().to_string_lossy().into_owned();
                (format!("{file}:{}", d.diagnostic.code()), d.severity)
            })
            .collect();
        found.sort();
        found
    };
    let unused_import = DiagnosticKind::UnusedImport.code();
    let default = reported("");
    assert!(
        default.contains(&(format!("Written:{unused_import}"), Severity::Information)),
        "{default:?}"
    );
    assert!(
        default
            .iter()
            .any(|(name, severity)| name.starts_with("Broken:") && *severity == Severity::Error),
        "a generated file's compilation error is reported: {default:?}"
    );
    assert!(
        !default.iter().any(|(name, _)| name.starts_with("Emitted:")),
        "a generated file's lint is off by default: {default:?}"
    );

    for toml in [
        "[lint]\ngenerated = false\n",
        &format!("[lint.rules]\n\"{unused_import}\" = \"warning\"\n"),
    ] {
        let found = reported(toml);
        assert!(
            !found.iter().any(|(name, _)| name.starts_with("Emitted:")),
            "{toml}"
        );
        assert!(
            found.iter().any(|(name, _)| name.starts_with("Broken:")),
            "{toml}: {found:?}"
        );
    }
    let opted_in = reported("[lint]\ngenerated = true\n");
    assert!(
        opted_in.contains(&(format!("Emitted:{unused_import}"), Severity::Information)),
        "{opted_in:?}"
    );
    assert!(opted_in.iter().any(|(name, _)| name.starts_with("Broken:")));
}

/// Leaves a write pending on `db`'s revision, so every query on it or a
/// clone unwinds as canceled until all handles but the returned writer's

#[test]
fn run_check_halts_on_malformed_vlie_toml() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("Foo.java"), "class Foo {}").unwrap();
    std::fs::write(tmp.path().join(".vlie.toml"), "this is not valid toml [[[").unwrap();

    let Err(err) = run_check(tmp.path(), None, Some(1)) else {
        panic!("expected run_check to fail on malformed/invalid .vlie.toml");
    };
    assert!(matches!(
        err,
        CheckError::Config(vlie_sync_dispatch::ConfigError::Toml { .. })
    ));
}

#[test]
fn run_check_halts_on_invalid_lint_rule_setting() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("Foo.java"), "class Foo {}").unwrap();
    std::fs::write(
        tmp.path().join(".vlie.toml"),
        "[lint.rules]\n\"J08001\" = \"not-a-severity\"\n",
    )
    .unwrap();

    let Err(err) = run_check(tmp.path(), None, Some(1)) else {
        panic!("expected run_check to fail on malformed/invalid .vlie.toml");
    };
    assert!(matches!(
        err,
        CheckError::Config(vlie_sync_dispatch::ConfigError::Invalid {
            setting: vlie_sync_dispatch::InvalidSetting::InvalidRuleSetting { .. },
            ..
        })
    ));
}

#[test]
fn run_check_skips_unbuilt_on_error_severity_and_persists_item_tree_and_types() {
    let tmp = tempfile::TempDir::new().unwrap();
    let src = tmp.path().join("src");
    let extra = tmp.path().join("extra");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::create_dir_all(&extra).unwrap();
    for i in 0..80 {
        std::fs::write(
            src.join(format!("Built{i}.java")),
            format!("class Built{i} {{ int f() {{ return {i}; }} }}"),
        )
        .unwrap();
    }
    std::fs::write(
        extra.join("Unbuilt.java"),
        "class Unbuilt { int bad() { return \"nope\"; } }",
    )
    .unwrap();
    let src_canon = src.canonicalize().unwrap();
    let config = vlie_sync_dispatch::ProjectConfig {
        model_features: 0,
        module_edges_complete: None,
        included_builds: Vec::new(),
        failed_builds: Vec::new(),
        build_files: None,
        jar_pool: Vec::new(),
        working_set: Vec::new(),
        version: 2,
        synced_at: Some("2026-12-16T00:00:00Z".to_string()),
        build_system: Some("maven".to_string()),
        modules: vec![vlie_sync_dispatch::ModuleConfig {
            dependency_refs: Vec::new(),
            id: ":app".to_string(),
            display_name: None,
            path: None,
            source_roots: vec![vlie_sync_dispatch::sync::SourceRootConfig {
                path: "src".to_string(),
                kind: "source".to_string(),
                language: Some("java".to_string()),
                generated: false,
                package_prefix: None,
                excludes: Vec::new(),
            }],
            dependencies: Vec::new(),
            module_deps: Vec::new(),
            compiler: None,
            compilations: Vec::new(),
            java_module: None,
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
        }],
    };
    vlie_sync_dispatch::write_project_config(tmp.path(), &config).unwrap();

    let outcome = run_check_scoped(
        tmp.path(),
        None,
        Some(1),
        None,
        Some(Severity::Error),
        Measure { memos: true },
        |_| {},
    )
    .unwrap();
    assert!(
        outcome.diagnostics.is_empty(),
        "unexpected diagnostics: {:?}",
        outcome
            .diagnostics
            .iter()
            .map(|d| (d.path.display().to_string(), d.diagnostic.code()))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        outcome.file_timings.len(),
        80,
        "unbuilt catch-all files should be skipped under --min-severity error"
    );
    let store = open_store(
        &tmp.path().canonicalize().unwrap(),
        vlie_sync_dispatch::load_workspace_model_fingerprint(tmp.path()),
    )
    .unwrap();
    let built0 = src_canon.join("Built0.java");
    let text = std::fs::read_to_string(&built0).unwrap();
    let reader = Vfs::new().disk_reader();
    let scan = vlie_workspace::scan_workspace(&tmp.path().canonicalize().unwrap(), &reader);
    let built0 = vlie_core::logical_path(&built0);
    let entry = scan
        .read_files()
        .into_iter()
        .find(|file| file.path == built0)
        .map(|file| vlie_item_tree::persist::StoreEntry {
            path: file.path,
            compilation: file.compilation,
            language: file.language,
            content_hash: file.content_hash,
        })
        .unwrap();
    use vlie_store::Table;
    assert_eq!(
        vlie_item_tree::persist::present_masks(&store, &[entry], &vlie_service::workspace_indexes()),
        [Table::ItemTree.bit() | Table::TypeIndex.bit()],
        "vlie check should persist the item tree and the types alone"
    );
    // The run recorded what it measured, and a ledger over the same store
    // recalls it for the next run.
    use vlie_analysis::CostLedger;
    let costs = crate::StoreCosts::new(store.shared().clone()).unwrap();
    let file = vlie_analysis::CostKey::File(vlie_core::ContentHash::of(&text));
    assert!(
        costs.recall(&[file])[0].is_some(),
        "vlie check should record each file's measured cost"
    );
}

/// `[lint.groups]` promoting a group to `"error"` keeps unbuilt catch-all
/// files under `--min-severity error` and reports the promoted error.
#[test]
fn run_check_keeps_unbuilt_when_lint_group_promotes_to_error() {
    let tmp = tempfile::TempDir::new().unwrap();
    let src = tmp.path().join("src");
    let extra = tmp.path().join("extra");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::create_dir_all(&extra).unwrap();
    std::fs::write(src.join("Built.java"), "class Built {}").unwrap();
    std::fs::write(
        extra.join("Unbuilt.java"),
        "import java.util.List;\nclass Unbuilt {}\n",
    )
    .unwrap();
    std::fs::write(
        tmp.path().join(".vlie.toml"),
        "[lint.groups]\nunused = \"error\"\n",
    )
    .unwrap();
    let config = vlie_sync_dispatch::ProjectConfig {
        model_features: 0,
        module_edges_complete: None,
        included_builds: Vec::new(),
        failed_builds: Vec::new(),
        build_files: None,
        jar_pool: Vec::new(),
        working_set: Vec::new(),
        version: 2,
        synced_at: Some("2026-12-28T00:00:00Z".to_string()),
        build_system: Some("maven".to_string()),
        modules: vec![vlie_sync_dispatch::ModuleConfig {
            dependency_refs: Vec::new(),
            id: ":app".to_string(),
            display_name: None,
            path: None,
            source_roots: vec![vlie_sync_dispatch::sync::SourceRootConfig {
                path: "src".to_string(),
                kind: "source".to_string(),
                language: Some("java".to_string()),
                generated: false,
                package_prefix: None,
                excludes: Vec::new(),
            }],
            dependencies: Vec::new(),
            module_deps: Vec::new(),
            compiler: None,
            compilations: Vec::new(),
            java_module: None,
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
        }],
    };
    vlie_sync_dispatch::write_project_config(tmp.path(), &config).unwrap();

    let outcome = run_check_scoped(
        tmp.path(),
        None,
        Some(1),
        None,
        Some(Severity::Error),
        Measure::default(),
        |_| {},
    )
    .unwrap();
    assert_eq!(outcome.file_timings.len(), 2);
    assert!(
        outcome
            .diagnostics
            .iter()
            .any(|d| d.diagnostic.code() == "J50001" && d.severity == Severity::Error),
        "expected promoted J50001 error in unbuilt file, got: {:?}",
        outcome
            .diagnostics
            .iter()
            .map(|d| (
                d.path.display().to_string(),
                d.diagnostic.code(),
                d.severity
            ))
            .collect::<Vec<_>>()
    );
}

/// The reported codes of a check of `files` under the `.vlie.toml` text
/// `config`, each with its file and level, in path order.
fn check_paths(
    config: &str,
    files: &[(&str, &str)],
    min_severity: Option<Severity>,
) -> Vec<(String, &'static str, Severity)> {
    let tmp = tempfile::TempDir::new().unwrap();
    for (path, text) in files {
        let path = tmp.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    std::fs::write(tmp.path().join(".vlie.toml"), config).unwrap();
    let outcome = run_check_scoped(
        tmp.path(),
        None,
        Some(1),
        None,
        min_severity,
        Measure::default(),
        |_| {},
    )
    .unwrap();
    let mut found: Vec<_> = outcome
        .diagnostics
        .iter()
        .filter(|d| ["J50001", "K50001", "J08001", "K08001"].contains(&d.diagnostic.code()))
        .map(|d| {
            let name = d.path.file_name().unwrap().to_string_lossy();
            (name.into_owned(), d.diagnostic.code(), d.severity)
        })
        .collect();
    found.sort();
    found
}

/// REQ-6227: a `[[lint.overrides]]` entry sets a group for the files its
/// globs match, and the other files keep the project's level.
#[test]
fn run_check_applies_lint_overrides_by_path() {
    let files = [
        (
            "src/main/java/a/Main.java",
            "package a;\nimport java.util.List;\nclass Main {}\n",
        ),
        (
            "src/test/java/b/Test.java",
            "package b;\nimport java.util.List;\nclass Test {}\n",
        ),
        (
            "src/main/kotlin/c/Main.kt",
            "package c\nimport kotlin.collections.List\nclass Main\n",
        ),
        (
            "src/test/kotlin/d/Test.kt",
            "package d\nimport kotlin.collections.List\nclass Test\n",
        ),
    ];
    let names = |found: Vec<(String, &str, Severity)>| -> Vec<String> {
        found.into_iter().map(|(name, ..)| name).collect()
    };
    assert_eq!(
        names(check_paths("", &files, None)),
        ["Main.java", "Main.kt", "Test.java", "Test.kt"]
    );
    let config = "[lint.groups]\nunused = \"warning\"\n\
         [[lint.overrides]]\nfiles = [\"src/test/**\"]\n\
         [lint.overrides.groups]\nunused = \"off\"\n";
    assert_eq!(
        check_paths(config, &files, None),
        [
            ("Main.java".to_owned(), "J50001", Severity::Warning),
            ("Main.kt".to_owned(), "K50001", Severity::Warning),
        ]
    );
    // An entry that raises a code to an error meets `--min-severity error`.
    let config = "[[lint.overrides]]\nfiles = [\"src/test/**\"]\n\
         [lint.overrides.groups]\nunused = \"error\"\n";
    assert_eq!(
        check_paths(config, &files, Some(Severity::Error)),
        [
            ("Test.java".to_owned(), "J50001", Severity::Error),
            ("Test.kt".to_owned(), "K50001", Severity::Error),
        ]
    );
}

/// `[lint].exclude` turns a file's configurable diagnostics off and keeps
/// it indexed: its compiler errors are reported, and the types it declares
/// resolve in other files.
#[test]
fn run_check_keeps_an_excluded_file_indexed_and_its_errors_reported() {
    let files = [
        (
            "gen/p/Made.java",
            "package p;\nimport java.util.List;\npublic class Made { boolean flag = 1; }\n",
        ),
        (
            "src/q/Use.java",
            "package q;\nimport p.Made;\nimport java.util.List;\nclass Use { boolean b = new Made(); }\n",
        ),
    ];
    assert_eq!(
        check_paths("[lint]\nexclude = [\"gen/**\"]\n", &files, None),
        [
            ("Made.java".to_owned(), "J08001", Severity::Error),
            ("Use.java".to_owned(), "J08001", Severity::Error),
            ("Use.java".to_owned(), "J50001", Severity::Information),
        ]
    );
}

/// An unknown group name in `[lint.groups]` surfaces a warning with the
/// closest valid group suggestion while the check still succeeds.
#[test]
fn run_check_warns_on_unknown_lint_group_and_succeeds() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("A.java"), "class A {}\n").unwrap();
    std::fs::write(
        tmp.path().join(".vlie.toml"),
        "[lint.groups]\nperfomance = \"warning\"\n",
    )
    .unwrap();

    let outcome = run_check_scoped(
        tmp.path(),
        None,
        Some(1),
        None,
        None,
        Measure::default(),
        |_| {},
    )
    .unwrap();
    assert!(
        outcome
            .warnings
            .iter()
            .any(|w| w.contains("perfomance") && w.contains("performance")),
        "expected unknown-group warning with suggestion, got: {:?}",
        outcome.warnings
    );
}

/// REQ-8884: the join follows the analyzed source volume against the
/// classpath bytes, and a single-file check never joins.

#[test]
fn check_timings_total_and_zero_duration_throughput() {
    let timings = CheckTimings {
        warm: false,
        workspace_bootstrap: std::time::Duration::from_millis(10),
        classpath_bootstrap: std::time::Duration::from_millis(20),
        shared_warmup: std::time::Duration::from_millis(30),
        classpath_prefetch: std::time::Duration::from_millis(40),
        classpath_prefetch_joined: true,
        analysis: std::time::Duration::from_millis(100),
        stub_decode: std::time::Duration::from_millis(15),
        jobs: 1,
    };
    assert_eq!(
        timings.total(),
        std::time::Duration::from_millis(10 + 20 + 30 + 40 + 100)
    );
    let stats = SourceStats {
        files: 2,
        lines: 250,
        bytes: 4000,
        jars: 1,
        jar_bytes: 1024,
    };
    assert_eq!(stats.lines_per_second(std::time::Duration::ZERO), 0.0);
    assert!(
        (stats.lines_per_second(std::time::Duration::from_secs(2)) - 125.0).abs() < f64::EPSILON
    );
}

#[test]
fn check_base_returns_cancelled_when_already_cancelled() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("A.java"), "class A {}\n").expect("write java");
    let call = Arc::new(CallCancellation::default());
    call.cancel();
    let mut session = WorkspaceSession::default();
    session.set_cancellation(Some(call));
    let request = CheckRequest {
        project_dir: dir.path(),
        config_path: None,
        jobs_flag: Some(1),
        scope: CheckScope::WorkingSet,
        min_severity: None,
        reporting: CheckReporting {
            strict: false,
            measure: Measure::default(),
            format: OutputFormat::Text,
        },
    };
    let result = session.check_base(request, "HEAD", |_| {});
    assert!(
        matches!(
            result,
            Err(CheckError::Analysis(vlie_analysis::DriverError::Cancelled))
        ),
        "expected Cancelled error from check_base"
    );
}
