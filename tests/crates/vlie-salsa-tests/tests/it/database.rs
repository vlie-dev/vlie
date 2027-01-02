// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::{ContentHash, TargetVersions};

use vlie_salsa::{Language, SourceFile};

use salsa::{Database, Setter};
use smol_str::SmolStr;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use vlie_salsa::{
    AvailabilityLevel, ClasspathCompleteness, ClasspathInput, CompilerOptions, CompletionStats, Db,
    DefaultBuild, DiagnosticsConfig, Durability, FileCompilations, FileId, LanguageVersions,
    ModuleAssignments, ModulePlacements, SourcePaths, VlieDatabase, Workspace,
};
use vlie_test_mocks::{MockExtensionHost, database_with_validation_count};

use crate::support::default_config;

/// Cycle recovery: converges to `cap` by counting up from 0.
#[salsa::tracked(cycle_initial = cycle_counter_initial, returns(copy))]
fn cycle_counter(db: &dyn vlie_salsa::Db, input: CycleCounterInput) -> u32 {
    let prev = cycle_counter(db, input);
    std::cmp::min(prev + 1, input.cap(db))
}

fn cycle_counter_initial(
    _db: &dyn vlie_salsa::Db,
    _id: salsa::Id,
    _previous: Option<&u32>,
    _input: CycleCounterInput,
) -> u32 {
    0
}

#[salsa::input]
struct CycleCounterInput {
    #[returns(copy)]
    cap: u32,
}

#[test]
fn lookup_file_empty() {
    let db = VlieDatabase::new();
    assert!(db.lookup_file(FileId::new(0)).is_none());
}

#[test]
fn set_availability_all_levels() {
    let mut db = VlieDatabase::new();
    assert_eq!(db.availability(), AvailabilityLevel::Lexical);

    db.set_availability(AvailabilityLevel::OpenFilesParsed);
    assert_eq!(db.availability(), AvailabilityLevel::OpenFilesParsed);

    db.set_availability(AvailabilityLevel::FullyParsed);
    assert_eq!(db.availability(), AvailabilityLevel::FullyParsed);

    db.set_availability(AvailabilityLevel::FullSemantic);
    assert_eq!(db.availability(), AvailabilityLevel::FullSemantic);
}

#[test]
fn set_availability_monotonic_rejects_regression() {
    let mut db = VlieDatabase::new();
    db.set_availability(AvailabilityLevel::FullSemantic);
    assert_eq!(db.availability(), AvailabilityLevel::FullSemantic);

    // Attempting to regress is silently ignored.
    db.set_availability(AvailabilityLevel::Lexical);
    assert_eq!(
        db.availability(),
        AvailabilityLevel::FullSemantic,
        "availability must never regress"
    );
}

#[test]
fn insert_file_and_lookup() {
    let mut db = VlieDatabase::new();
    let file_id = FileId::new(42);

    let sf = SourceFile::new(
        &db,
        file_id,
        vlie_salsa::SourceText::from("class Foo {}"),
        ContentHash::of("class Foo {}"),
        Language::Java,
        smol_str::SmolStr::default(),
    );
    db.insert_file(file_id, sf);

    let found = db.lookup_file(file_id);
    assert!(found.is_some());
    assert_eq!(found.unwrap().file_id(&db), file_id);
}

#[test]
fn remove_file() {
    let mut db = VlieDatabase::new();
    let file_id = FileId::new(99);

    let sf = SourceFile::new(
        &db,
        file_id,
        vlie_salsa::SourceText::from("content"),
        ContentHash::of("content"),
        Language::Java,
        smol_str::SmolStr::default(),
    );
    db.insert_file(file_id, sf);
    assert!(db.lookup_file(file_id).is_some());

    db.remove_file(&file_id);
    assert!(db.lookup_file(file_id).is_none());
}

#[test]
fn clone_shares_files() {
    let mut db = VlieDatabase::new();
    let file_id = FileId::new(1);

    let sf = SourceFile::new(
        &db,
        file_id,
        vlie_salsa::SourceText::from("test"),
        ContentHash::of("test"),
        Language::Java,
        smol_str::SmolStr::default(),
    );
    db.insert_file(file_id, sf);

    let db2 = db.clone();
    assert!(db2.lookup_file(file_id).is_some());

    assert_eq!(db.availability(), db2.availability());
}

/// Raising the level is no Salsa write, so it neither waits for a
/// snapshot nor cancels the query one runs (REQ-7920).
#[test]
fn raising_availability_leaves_a_snapshot_running() {
    let mut db = VlieDatabase::new();
    let snapshot = db.clone();
    let revision = salsa::plumbing::current_revision(&snapshot);
    db.set_availability(AvailabilityLevel::FullSemantic);
    snapshot.unwind_if_revision_cancelled();
    assert_eq!(salsa::plumbing::current_revision(&snapshot), revision);
    assert_eq!(snapshot.availability(), AvailabilityLevel::FullSemantic);
}

/// A clone reads the level the original reaches, and one that raises the level
/// itself can't be undone by a lower level from the other.
#[test]
fn clone_shares_availability() {
    let mut first = VlieDatabase::new();
    let mut second = first.clone();
    assert_eq!(second.availability(), AvailabilityLevel::Lexical);

    first.set_availability(AvailabilityLevel::OpenFilesParsed);
    assert_eq!(second.availability(), AvailabilityLevel::OpenFilesParsed);

    second.set_availability(AvailabilityLevel::FullSemantic);
    first.set_availability(AvailabilityLevel::FullyParsed);
    assert_eq!(first.availability(), AvailabilityLevel::FullSemantic);
    assert_eq!(second.availability(), AvailabilityLevel::FullSemantic);
}

#[salsa::tracked(returns(copy))]
fn workspace_size(db: &dyn vlie_salsa::Db) -> usize {
    vlie_salsa::Db::workspace(db).map_or(0, |w| w.files(db).len())
}

/// REQ-0400: a query that read the workspace handle, or its absence,
/// runs again when the handle is set or replaced, as an editor asks
/// before indexing ends and again after it.
#[test]
fn a_query_follows_the_workspace_handle_it_read() {
    let mut db = VlieDatabase::new();
    assert_eq!(workspace_size(&db), 0);
    let first = vlie_salsa::Workspace::new(&db, Arc::from([FileId::new(0)]));
    vlie_salsa::Db::set_workspace(&mut db, first);
    assert_eq!(workspace_size(&db), 1);
    let second = vlie_salsa::Workspace::new(&db, Arc::from([FileId::new(0), FileId::new(1)]));
    vlie_salsa::Db::set_workspace(&mut db, second);
    assert_eq!(workspace_size(&db), 2);
}

/// Reapplying workspace configuration must leave cached queries verified.
#[test]
fn equal_rename_options_do_not_revalidate_queries() {
    use std::sync::atomic::AtomicUsize;
    use vlie_core::config_defaults::{ExtractLocalOptions, RenameOptions};

    let validated = Arc::new(AtomicUsize::new(0));
    let mut db = database_with_validation_count(validated.clone());
    for options in [
        RenameOptions::default(),
        RenameOptions {
            rename_accessors: false,
            rename_in_strings_and_comments: true,
        },
    ] {
        db.set_rename_options(options);
        assert_eq!(db.rename_options(), options);
        assert_eq!(workspace_size(&db), 0);
        let revision = salsa::plumbing::current_revision(&db);
        let before = validated.load(Ordering::Relaxed);
        db.set_rename_options(options);
        assert_eq!(workspace_size(&db), 0);
        assert_eq!(validated.load(Ordering::Relaxed), before);
        assert_eq!(salsa::plumbing::current_revision(&db), revision);
    }

    let extract = ExtractLocalOptions {
        replace_all_occurrences: true,
        declare_final: false,
        use_var: false,
    };
    db.set_extract_local_options(extract);
    assert_eq!(db.extract_local_options(), extract);
    let revision = salsa::plumbing::current_revision(&db);
    let before = validated.load(Ordering::Relaxed);
    db.set_extract_local_options(extract);
    assert_eq!(validated.load(Ordering::Relaxed), before);
    assert_eq!(salsa::plumbing::current_revision(&db), revision);
}

#[test]
fn singleton_handles_start_none_and_store_values() {
    use std::collections::{BTreeMap, BTreeSet};

    let mut db = VlieDatabase::default();
    assert!(db.classpath().is_none());
    assert!(db.workspace_handle().is_none());
    assert!(db.module_assignments().is_none());
    assert!(db.language_versions().is_none());
    assert!(db.file_compilations().is_none());
    assert!(db.completion_stats().is_none());
    assert!(db.classpath_completeness().is_none());
    assert!(db.default_build().is_none());
    assert!(db.module_placements().is_none());
    assert!(db.source_paths().is_none());
    assert!(db.compiler_options().is_none());
    assert!(db.external_diagnostics().is_none());
    assert!(db.extension_config_files().is_none());
    assert!(db.diagnostics_config().is_none());
    assert!(db.diagnostics_configs().is_empty());
    assert!(db.active_extensions().extensions.is_empty());

    let cp = ClasspathInput::new(&db, Arc::from([]));
    db.set_classpath(cp);
    assert!(db.classpath().is_some());

    let ws = Workspace::new(&db, Arc::from([FileId::new(1)]));
    db.set_workspace_handle(ws);
    assert_eq!(db.workspace_handle().unwrap().files(&db).len(), 1);

    let mut by_file = BTreeMap::new();
    by_file.insert(FileId::new(1), SmolStr::new("shapes"));
    let assignments = ModuleAssignments::new(&db, by_file, BTreeMap::new());
    db.set_module_assignments(assignments);
    let stored = db.module_assignments().unwrap();
    assert_eq!(
        stored.module_of(&db, FileId::new(1)),
        Some(SmolStr::new("shapes"))
    );
    assert_eq!(stored.module_of(&db, FileId::new(2)), None);

    let versions = LanguageVersions::new(&db, BTreeMap::new(), TargetVersions::default());
    db.set_language_versions(versions);
    assert!(db.language_versions().is_some());

    let fc = FileCompilations::new(&db, BTreeMap::new(), BTreeMap::new());
    db.set_file_compilations(fc);
    assert!(db.file_compilations().is_some());

    let stats = CompletionStats::new(&db, Arc::default());
    db.set_completion_stats(stats);
    assert!(db.completion_stats().is_some());

    let cc = ClasspathCompleteness::new(&db, BTreeSet::from([FileId::new(1)]));
    db.set_classpath_completeness(cc);
    assert!(
        db.classpath_completeness()
            .unwrap()
            .is_incomplete(&db, FileId::new(1))
    );

    let def_build = DefaultBuild::new(&db, BTreeSet::from([FileId::new(2)]));
    db.set_default_build(def_build);
    assert!(!db.default_build().unwrap().builds(&db, FileId::new(2)));

    let mp = ModulePlacements::new(&db, BTreeMap::new());
    db.set_module_placements(mp);
    assert!(db.module_placements().is_some());

    let sp = SourcePaths::new(&db, BTreeMap::new(), None, BTreeSet::new());
    db.set_source_paths(sp);
    assert!(db.source_paths().is_some());

    let co = CompilerOptions::new(
        &db,
        BTreeMap::new(),
        BTreeMap::new(),
        Arc::default(),
        BTreeMap::new(),
        Arc::from([]),
    );
    db.set_compiler_options(co);
    assert!(db.compiler_options().is_some());

    let ext_diag = vlie_salsa::ExternalDiagnostics::new(&db, Arc::from([]), Arc::from([]));
    db.set_external_diagnostics(ext_diag);
    assert!(db.external_diagnostics().is_some());

    let ext_cfg = vlie_salsa::ExtensionConfigFiles::new(
        &db,
        SmolStr::new("/ws"),
        Arc::from([]),
        Arc::from([]),
    );
    db.set_extension_config_files(ext_cfg);
    assert_eq!(db.extension_config_files().unwrap().root(&db), "/ws");

    let cfg = DiagnosticsConfig::new(
        &db,
        BTreeSet::new(),
        BTreeSet::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        true,
        None,
        None,
    );
    db.set_diagnostics_config(cfg);
    assert!(db.diagnostics_config().is_some());
    assert_eq!(db.diagnostics_configs().len(), 1);
}

/// Verifies that a self-referential tracked query with `cycle_initial` converges
/// without panicking. Without cycle_initial, this query would cause Salsa to panic
/// with a cycle error.
#[test]
fn cycle_recovery_converges_without_panic() {
    let db = VlieDatabase::new();
    let input = CycleCounterInput::new(&db, 3);
    // cycle_counter calls itself recursively. With cycle_initial=0 and cap=3,
    // Salsa fixpoint iteration converges to 3.
    let result = cycle_counter(&db, input);
    assert_eq!(result, 3, "cycle must converge to the cap value");
}

#[salsa::tracked(returns(copy))]
fn read_active_extensions_inner(db: &dyn vlie_salsa::Db) -> usize {
    db.active_extensions().enable.len()
}

#[salsa::tracked(returns(copy))]
fn read_active_extensions(db: &dyn vlie_salsa::Db) -> usize {
    read_active_extensions_inner(db)
}

#[test]
fn set_extension_host_updates_at_high_durability_and_skips_equal_writes() {
    use std::collections::BTreeSet;
    use std::sync::atomic::AtomicUsize;

    let validated = Arc::new(AtomicUsize::new(0));
    let mut db = database_with_validation_count(validated.clone());
    let enable = BTreeSet::from([SmolStr::new("ext.a")]);
    db.set_extension_host(
        Arc::new(vlie_extension_abi::NoExtensions),
        enable.clone(),
        BTreeSet::new(),
    );
    assert_eq!(read_active_extensions(&db), 1);

    // Reapplying equal ActiveExtensions does not bump revision.
    let rev = salsa::plumbing::current_revision(&db);
    db.set_extension_host(
        Arc::new(vlie_extension_abi::NoExtensions),
        enable,
        BTreeSet::new(),
    );
    assert_eq!(salsa::plumbing::current_revision(&db), rev);

    // LOW writes take the durability fast path for active_extensions readers.
    let before = validated.load(Ordering::Relaxed);
    salsa::Database::synthetic_write(&mut db, salsa::Durability::LOW);
    assert_eq!(read_active_extensions(&db), 1);
    assert_eq!(validated.load(Ordering::Relaxed) - before, 1);
}

#[test]
fn stale_load_is_scoped_to_current_revision_and_gc_sweep_preserves_results() {
    use vlie_salsa::Db as _;

    let mut db = VlieDatabase::new();
    assert!(!db.has_stale_load());
    db.mark_stale_load();
    assert!(db.has_stale_load());

    salsa::Database::synthetic_write(&mut db, salsa::Durability::LOW);
    assert!(!db.has_stale_load());

    assert_eq!(workspace_size(&db), 0);
    db.gc_sweep();
    assert_eq!(workspace_size(&db), 0);
}

#[salsa::tracked(returns(copy))]
fn read_len_with_checkpoint(db: &dyn vlie_salsa::Db, file: SourceFile) -> usize {
    let len = file.content(db).len();
    db.unwind_if_revision_cancelled();
    len
}

/// A writer on its own thread cancels an active query on a worker thread's
/// cloned snapshot (`Cancelled::PendingWrite`) and completes once the
/// worker drops its snapshot, leaving `outstanding_snapshots() == 0`.
#[test]
fn writer_cancels_concurrent_snapshot_and_completes_once_dropped() {
    use std::sync::Barrier;

    let entered = Arc::new(Barrier::new(2));
    let cancel_flag_set = Arc::new(Barrier::new(2));
    let entered_hook = Arc::clone(&entered);
    let cancel_hook = Arc::clone(&cancel_flag_set);
    let hooked = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let hooked_cb = Arc::clone(&hooked);
    let cancel_signaled = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let cancel_signaled_cb = Arc::clone(&cancel_signaled);

    let mut db = VlieDatabase::with_event_hook(move |event: salsa::Event| {
        if matches!(event.kind, salsa::EventKind::WillExecute { .. })
            && !hooked_cb.swap(true, Ordering::AcqRel)
        {
            entered_hook.wait();
            cancel_hook.wait();
        } else if matches!(event.kind, salsa::EventKind::DidSetCancellationFlag)
            && !cancel_signaled_cb.swap(true, Ordering::AcqRel)
        {
            cancel_hook.wait();
        }
    });
    let id = FileId::new(1);
    let sf = SourceFile::new(
        &db,
        id,
        vlie_salsa::SourceText::from("class A {}"),
        ContentHash::of("class A {}"),
        Language::Java,
        SmolStr::new("A.java"),
    );
    db.insert_file(id, sf);

    let worker_db = db.clone();
    assert_eq!(db.outstanding_snapshots(), 1);
    let worker = std::thread::spawn(move || {
        // SAFETY (AssertUnwindSafe): `worker_db` is dropped immediately on
        // unwind and never observed after `catch`.
        salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
            read_len_with_checkpoint(&worker_db, sf)
        }))
    });

    // Wait until the worker is actively executing inside Salsa, then write
    // on the owner thread. `DidSetCancellationFlag` releases the worker
    // deterministically so it hits its cancellation checkpoint and drops
    // its snapshot.
    entered.wait();
    sf.set_text(&mut db)
        .to(vlie_salsa::SourceText::from("class Updated {}"));

    let worker_result = worker.join().unwrap();
    assert!(
        matches!(worker_result, Err(salsa::Cancelled::PendingWrite)),
        "expected worker snapshot to cancel on write, got {worker_result:?}"
    );
    assert_eq!(db.outstanding_snapshots(), 0);
    assert_eq!(read_len_with_checkpoint(&db, sf), "class Updated {}".len());
}

/// The singletons of `db` that are set, read the way a query reads them.
#[salsa::tracked(returns(clone))]
fn set_singletons(db: &dyn Db) -> Vec<&'static str> {
    [
        ("classpath", db.classpath().is_some()),
        ("workspace", db.workspace().is_some()),
        ("language versions", db.language_versions().is_some()),
        ("module assignments", db.module_assignments().is_some()),
        ("file compilations", db.file_compilations().is_some()),
        ("completion stats", db.completion_stats().is_some()),
        ("completeness", db.classpath_completeness().is_some()),
        ("default build", db.default_build().is_some()),
        ("module placements", db.module_placements().is_some()),
        ("source paths", db.source_paths().is_some()),
        ("compiler options", db.compiler_options().is_some()),
        ("external diagnostics", db.external_diagnostics().is_some()),
        ("diagnostics configs", !db.diagnostics_configs().is_empty()),
        ("extensions", !db.active_extensions().enable.is_empty()),
        ("extension files", db.extension_config_files().is_some()),
        ("rename options", !db.rename_options().rename_accessors),
        ("extract options", !db.extract_local_options().declare_final),
    ]
    .into_iter()
    .filter_map(|(name, set)| set.then_some(name))
    .collect()
}

/// REQ-0400: a query that found a singleton unset runs again once it is set,
/// whichever singleton it is.
#[test]
fn a_query_follows_each_singleton_from_unset_to_set() {
    use std::collections::{BTreeMap, BTreeSet};
    use vlie_core::config_defaults::{ExtractLocalOptions, RenameOptions};

    type Install = fn(&mut VlieDatabase);
    let steps: [(&str, Install); 17] = [
        ("classpath", |db| {
            db.set_classpath(ClasspathInput::new(db, Arc::from([])));
        }),
        ("workspace", |db| {
            let workspace = Workspace::new(db, Arc::from([]));
            Db::set_workspace(db, workspace);
        }),
        ("language versions", |db| {
            let versions = LanguageVersions::new(db, BTreeMap::new(), TargetVersions::default());
            db.set_language_versions(versions);
        }),
        ("module assignments", |db| {
            let assignments = ModuleAssignments::new(db, BTreeMap::new(), BTreeMap::new());
            db.set_module_assignments(assignments);
        }),
        ("file compilations", |db| {
            let compilations = FileCompilations::new(db, BTreeMap::new(), BTreeMap::new());
            db.set_file_compilations(compilations);
        }),
        ("completion stats", |db| {
            db.set_completion_stats(CompletionStats::new(db, Arc::default()));
        }),
        ("completeness", |db| {
            db.set_classpath_completeness(ClasspathCompleteness::new(db, BTreeSet::new()));
        }),
        ("default build", |db| {
            db.set_default_build(DefaultBuild::new(db, BTreeSet::new()));
        }),
        ("module placements", |db| {
            db.set_module_placements(ModulePlacements::new(db, BTreeMap::new()));
        }),
        ("source paths", |db| {
            let paths = SourcePaths::new(db, BTreeMap::new(), None, BTreeSet::new());
            db.set_source_paths(paths);
        }),
        ("compiler options", |db| {
            let options = CompilerOptions::new(
                db,
                BTreeMap::new(),
                BTreeMap::new(),
                Arc::default(),
                BTreeMap::new(),
                Arc::from([]),
            );
            db.set_compiler_options(options);
        }),
        ("external diagnostics", |db| {
            let diagnostics =
                vlie_salsa::ExternalDiagnostics::new(db, Arc::from([]), Arc::from([]));
            db.set_external_diagnostics(diagnostics);
        }),
        ("diagnostics configs", |db| {
            db.set_diagnostics_config(default_config(db));
        }),
        ("extensions", |db| {
            let host = Arc::new(vlie_extension_abi::NoExtensions);
            db.set_extension_host(host, BTreeSet::from(["ext.a".into()]), BTreeSet::new());
        }),
        ("extension files", |db| {
            let files = vlie_salsa::ExtensionConfigFiles::new(
                db,
                SmolStr::new("/ws"),
                Arc::from([]),
                Arc::from([]),
            );
            db.set_extension_config_files(files);
        }),
        ("rename options", |db| {
            db.set_rename_options(RenameOptions {
                rename_accessors: false,
                ..RenameOptions::default()
            });
        }),
        ("extract options", |db| {
            db.set_extract_local_options(ExtractLocalOptions {
                declare_final: false,
                ..ExtractLocalOptions::default()
            });
        }),
    ];

    let mut db = VlieDatabase::new();
    let mut expected = Vec::new();
    assert_eq!(set_singletons(&db), expected);
    for (name, install) in steps {
        install(&mut db);
        expected.push(name);
        assert_eq!(set_singletons(&db), expected, "after setting the {name}");
    }
}

/// What a caller that holds only the [`Db`] trait does to the file map is what
/// the database itself then answers, and the other way round.
#[test]
fn the_file_map_is_one_through_the_trait_and_the_database() {
    let mut db = VlieDatabase::new();
    let (held, unknown) = (FileId::new(3), FileId::new(4));
    let file = SourceFile::new(
        &db,
        held,
        vlie_salsa::SourceText::from("class A {}"),
        ContentHash::of("class A {}"),
        Language::Java,
        SmolStr::new("A.java"),
    );
    let through_trait: &mut dyn Db = &mut db;
    through_trait.insert_file(held, file);
    assert!(through_trait.lookup_file(held) == Some(file));
    assert!(through_trait.lookup_file(unknown).is_none());
    assert_eq!(through_trait.file_durability(held), Some(Durability::LOW));

    through_trait.set_file_durability(held, Durability::HIGH);
    through_trait.set_file_durability(unknown, Durability::HIGH);
    assert_eq!(db.file_durability(held), Some(Durability::HIGH));
    assert_eq!(db.file_durability(unknown), None, "nothing to record it on");

    // Registering a file again starts over at the durability of a new input.
    db.insert_file(held, file);
    let through_trait: &mut dyn Db = &mut db;
    assert_eq!(through_trait.file_durability(held), Some(Durability::LOW));
    through_trait.remove_file(&unknown);
    assert!(through_trait.lookup_file(held).is_some());
    through_trait.remove_file(&held);
    assert!(db.lookup_file(held).is_none());
    assert_eq!(db.file_durability(held), None);
}

/// The lease on a shared library cache lasts as long as any handle on the
/// database, its rebuild included, and no longer.
#[test]
fn a_library_cache_lease_lasts_as_long_as_the_handles_that_read_it() {
    let lease = Arc::new(());
    let mut db = VlieDatabase::new();
    db.set_library_cache_lease(Some(lease.clone()));
    let snapshot = db.clone();
    let rebuilt = db.rebuild_into(VlieDatabase::new());
    assert_eq!(Arc::strong_count(&lease), 4);

    db.set_library_cache_lease(None);
    assert_eq!(Arc::strong_count(&lease), 3, "the others still read it");
    drop(snapshot);
    drop(rebuilt);
    assert_eq!(Arc::strong_count(&lease), 1);
}

fn extension(id: &str) -> vlie_extension_abi::ExtensionInfo {
    vlie_extension_abi::ExtensionInfo {
        id: id.into(),
        content_hash: [0; 32],
        referenced_names: Vec::new(),
        processor: None,
        annotations: Vec::new(),
        local_types: Vec::new(),
        helpers: Vec::new(),
        stripped_elements: Vec::new(),
        sneaky_throws_annotations: Vec::new(),
        config_files: Vec::new(),
        config_import: None,
    }
}

/// The host and the identities a query reads change together, for the
/// database, its later clones and its rebuild.
#[test]
fn the_extension_host_changes_with_the_identities_it_lists() {
    use std::collections::BTreeSet;

    let ids = |db: &dyn Db| {
        let host: Vec<_> = db.extension_host().extensions().to_vec();
        assert_eq!(db.active_extensions().extensions.as_ref(), host);
        host.into_iter().map(|e| e.id).collect::<Vec<_>>()
    };
    let mut db = VlieDatabase::new();
    assert!(ids(&db).is_empty());
    for listed in [&["a", "b"][..], &["b"], &[]] {
        let host = MockExtensionHost::new(listed.iter().map(|id| extension(id)).collect());
        db.set_extension_host(Arc::new(host), BTreeSet::new(), BTreeSet::new());
        assert_eq!(ids(&db), listed);
        assert_eq!(ids(&db.clone()), listed);
        assert_eq!(ids(&db.rebuild_into(VlieDatabase::new())), listed);
    }
}

/// A byte names the level of its own number, and one past the last level is
/// read as full availability with a warning, never as less than it.
#[test]
fn an_unknown_availability_byte_reads_as_full_availability() {
    use AvailabilityLevel::{FullSemantic, FullyParsed, Lexical, OpenFilesParsed};

    for (byte, level, warnings) in [
        (0, Lexical, 0),
        (1, OpenFilesParsed, 0),
        (2, FullyParsed, 0),
        (3, FullSemantic, 0),
        (4, FullSemantic, 1),
        (99, FullSemantic, 1),
        (u8::MAX, FullSemantic, 1),
    ] {
        let heard = EventCount::default();
        let read =
            tracing::subscriber::with_default(heard.clone(), || AvailabilityLevel::from(byte));
        assert_eq!(read, level, "{byte}");
        assert_eq!(heard.0.load(Ordering::Relaxed), warnings, "{byte}");
    }
}

/// Counts the events of the thread that installs it.
#[derive(Clone, Default)]
struct EventCount(Arc<std::sync::atomic::AtomicUsize>);

impl tracing::Subscriber for EventCount {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        if *event.metadata().level() == tracing::Level::WARN {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}
