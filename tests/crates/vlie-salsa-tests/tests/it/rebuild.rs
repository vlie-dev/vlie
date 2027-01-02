// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use salsa::Setter;
use vlie_core::{ContentHash, Language};

use salsa::Durability;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use vlie_salsa::{AvailabilityLevel, Db};
use vlie_salsa::{
    ClasspathCompleteness, ClasspathInput, CompilerOptions, CompletionStats, DefaultBuild,
    DiagnosticsConfig, ExtensionConfigFiles, ExternalDiagnostics, FileCompilations, FileId,
    LanguageVersions, ModuleAssignments, ModulePlacements, SourceFile, SourcePaths, VlieDatabase,
    Workspace,
};

#[salsa::tracked(returns(copy))]
fn workspace_bytes(db: &dyn Db) -> usize {
    let Some(workspace) = db.workspace() else {
        return 0;
    };
    workspace
        .files(db)
        .iter()
        .filter_map(|&id| db.lookup_file(id))
        .map(|file| file.content(db).len())
        .sum()
}

fn database() -> VlieDatabase {
    let mut db = VlieDatabase::new();
    let ids = [FileId::new(0), FileId::new(1)];
    for (id, text) in ids.iter().zip(["class A {}", "class Bee {}"]) {
        let file = SourceFile::new(
            &db,
            *id,
            vlie_salsa::SourceText::from(text),
            ContentHash::of(text),
            Language::Java,
            format!("p/{text}.java").into(),
        );
        db.insert_file(*id, file);
    }
    let workspace = Workspace::new(&db, Arc::from(ids));
    db.set_workspace_handle(workspace);
    db.set_availability(AvailabilityLevel::FullSemantic);
    db
}

/// ADR-0871: a rebuilt database answers every query as the original
/// does, under the same file ids, and keeps the availability level.
#[test]
fn a_rebuilt_database_answers_as_the_original() {
    let db = database();
    let before = workspace_bytes(&db);
    let rebuilt = db.rebuild_into(VlieDatabase::new());
    assert_eq!(workspace_bytes(&rebuilt), before);
    assert_eq!(rebuilt.availability(), AvailabilityLevel::FullSemantic);
    for id in [FileId::new(0), FileId::new(1)] {
        let (old, new) = (
            db.lookup_file(id).unwrap(),
            rebuilt.lookup_file(id).unwrap(),
        );
        assert_eq!(old.content(&db), new.content(&rebuilt));
        assert_eq!(old.path(&db), new.path(&rebuilt));
    }
}

/// ADR-0871: each file keeps the durability the VFS last set its text
/// at, so a library file stays `HIGH` and an open document `LOW`.
#[test]
fn a_rebuild_keeps_each_files_durability() {
    let mut db = VlieDatabase::new();
    let changes = [
        (FileId::new(0), "p/Lib.java", Durability::HIGH),
        (FileId::new(1), "p/Open.java", Durability::MEDIUM),
    ]
    .map(|(id, path, durability)| vlie_salsa::VfsChange::Create {
        file_id: id,
        content: Arc::from("class A {}"),
        language: Language::Java,
        path: path.into(),
        durability,
        undecodable: None,
    });
    vlie_salsa::apply_vfs_changes(&mut db, &changes);
    vlie_salsa::apply_vfs_changes(
        &mut db,
        &[vlie_salsa::VfsChange::modify(
            FileId::new(1),
            Arc::from("class B {}"),
            Durability::LOW,
        )],
    );
    let rebuilt = db.rebuild_into(VlieDatabase::new());
    assert_eq!(
        rebuilt.file_durability(FileId::new(0)),
        Some(Durability::HIGH)
    );
    assert_eq!(
        rebuilt.file_durability(FileId::new(1)),
        Some(Durability::LOW)
    );
}

/// ADR-0871: the rebuilt database shares no file table with the
/// original, so an edit to one never reaches the other.
#[test]
fn a_rebuilt_database_takes_edits_of_its_own() {
    let db = database();
    let mut rebuilt = db.rebuild_into(VlieDatabase::new());
    let file = rebuilt.lookup_file(FileId::new(0)).unwrap();
    file.set_text(&mut rebuilt)
        .to(vlie_salsa::SourceText::from("class Longer {}"));
    assert_eq!(workspace_bytes(&rebuilt), 27);
    assert_eq!(workspace_bytes(&db), 22);
}

/// ADR-0871: the database the caller hands in keeps its event callback,
/// so a rebuilt database with logs still logs the queries it runs.
#[test]
fn a_rebuild_keeps_the_event_callback_of_its_target() {
    let db = database();
    let logs: Arc<parking_lot::Mutex<Option<Vec<String>>>> =
        Arc::new(parking_lot::Mutex::new(Some(Vec::new())));
    let rebuilt = db.rebuild_into(VlieDatabase::with_logs(logs.clone()));
    workspace_bytes(&rebuilt);
    let ran = logs.lock().take().unwrap();
    assert!(
        ran.iter().any(|event| event.contains("workspace_bytes")),
        "the rebuilt database logged nothing: {ran:?}"
    );
}

/// ADR-0871: every singleton handle set on a database is set on its
/// rebuild, with the same value.
#[test]
fn a_rebuild_copies_every_singleton_handle() {
    use std::collections::{BTreeMap, BTreeSet};

    use smol_str::SmolStr;

    let mut db = database();
    let file = FileId::new(0);
    let module = SmolStr::from("m");
    let rename_options = vlie_core::config_defaults::RenameOptions {
        rename_accessors: false,
        rename_in_strings_and_comments: true,
    };
    db.set_rename_options(rename_options);
    let extract_options = vlie_core::config_defaults::ExtractLocalOptions {
        replace_all_occurrences: true,
        declare_final: false,
        use_var: false,
    };
    db.set_extract_local_options(extract_options);
    let reader = Arc::new(vlie_test_mocks::MemoryLibrarySourceReader::new());
    reader.insert_entry("/libs/sources.jar", "p/A.java", "class A {}");
    let view = vlie_salsa::LibrarySources::new(reader.clone());
    let binary_reader = vlie_test_mocks::MemoryBinaryArchiveReader::default();
    let binary_reads = binary_reader.read_counter();
    let binaries = vlie_salsa::LibraryBinaries::new(Arc::new(binary_reader));
    let classpath = ClasspathInput::builder(Arc::from([]))
        .library_binaries(Some(binaries.clone()))
        .library_sources(Some(view.clone()))
        .new(&db);
    db.set_classpath(classpath);
    db.set_language_versions(
        LanguageVersions::builder(BTreeMap::new(), vlie_core::TargetVersions::default())
            .detected_compiler(Some(vlie_core::JavaVersion::V25))
            .new(&db),
    );
    db.set_module_assignments(
        ModuleAssignments::builder(BTreeMap::from([(file, module.clone())]), BTreeMap::new())
            .declared_modules(BTreeMap::from([(module.clone(), module.clone())]))
            .generated_roots(BTreeSet::from([SmolStr::new("out/generated")]))
            .workspace_roots(BTreeSet::from([SmolStr::new("/w")]))
            .new(&db),
    );
    let test = vlie_salsa::CompilationId {
        module: module.clone(),
        name: SmolStr::new("test"),
    };
    db.set_file_compilations(
        FileCompilations::builder(BTreeMap::new(), BTreeMap::new())
            .tests(BTreeSet::from([test.clone()]))
            .jar_releases(BTreeMap::from([(test.clone(), 17)]))
            .new(&db),
    );
    db.set_completion_stats(CompletionStats::new(
        &db,
        Arc::new(vlie_salsa::UsageCounts::default()),
    ));
    db.set_classpath_completeness(ClasspathCompleteness::new(&db, BTreeSet::from([file])));
    db.set_default_build(DefaultBuild::new(&db, BTreeSet::from([file])));
    db.set_module_placements(ModulePlacements::new(&db, BTreeMap::new()));
    let own_source_paths = BTreeMap::from([
        (
            vlie_salsa::CompilationId {
                module: module.clone(),
                name: "main".into(),
            },
            Some(vec!["own".into()]),
        ),
        (test.clone(), None),
    ]);
    db.set_source_paths(
        SourcePaths::builder(
            BTreeMap::from([(module.clone(), vec!["shared".into()])]),
            Some(vec![module.clone()]),
            BTreeSet::from([file]),
        )
        .by_compilation(own_source_paths.clone())
        .new(&db),
    );
    db.set_compiler_options(
        CompilerOptions::builder(
            BTreeMap::new(),
            BTreeMap::new(),
            Arc::default(),
            BTreeMap::new(),
            Arc::from([]),
        )
        .unpinned_compilations(BTreeSet::from([test.clone()]))
        .unpinned_modules(BTreeSet::from([module.clone()]))
        .module_names(BTreeMap::from([(SmolStr::new("root::m"), module.clone())]))
        .new(&db),
    );
    db.set_external_diagnostics(ExternalDiagnostics::new(&db, Arc::from([]), Arc::from([])));
    let unused_group = vlie_diagnostics::DiagnosticGroup::parse("unused").unwrap();
    let path_lints = vlie_diagnostics::PathLints::new(
        SmolStr::new("/w"),
        SmolStr::default(),
        vlie_diagnostics::PathGlobs::compile(vec!["gen/**".to_owned()]).unwrap(),
        Box::default(),
    );
    let mut baseline =
        vlie_salsa::Baseline::new(std::path::Path::new("/w"), std::path::Path::new("/w"));
    baseline.record(
        std::path::Path::new("/w/src/A.java"),
        "J03001".to_string(),
        "unused import",
    );
    let baseline = Arc::new(baseline);
    db.set_diagnostics_config(
        DiagnosticsConfig::builder(
            BTreeSet::from(["J03001".to_string()]),
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            false,
            None,
            None,
        )
        .lint_generated(true)
        .rule_params(BTreeMap::from([(
            SmolStr::new("J60001"),
            BTreeMap::from([(
                SmolStr::new("max"),
                vlie_diagnostics::RuleParamValue::Int(120),
            )]),
        )]))
        .group_overrides(BTreeMap::from([(unused_group, None)]))
        .path_lints(path_lints.clone())
        .baseline(Some(Arc::clone(&baseline)))
        .new(&db),
    );
    db.set_extension_host(
        Arc::new(vlie_extension_abi::NoExtensions),
        BTreeSet::from([module.clone()]),
        BTreeSet::new(),
    );
    db.set_extension_config_files(ExtensionConfigFiles::new(
        &db,
        module.clone(),
        Arc::from([]),
        Arc::from([]),
    ));

    let new = db.rebuild_into(VlieDatabase::new());
    let n = &new;
    assert!(n.classpath().is_some());
    let rebuilt_view = n.classpath().unwrap().library_sources(n).as_ref().unwrap();
    assert_eq!(rebuilt_view, &view);
    let rebuilt_binaries = n.classpath().unwrap().library_binaries(n).as_ref().unwrap();
    assert_eq!(rebuilt_binaries, &binaries);
    assert_eq!(binary_reads.load(std::sync::atomic::Ordering::Relaxed), 0);
    assert_eq!(
        rebuilt_binaries
            .reader()
            .read_archive(std::path::Path::new("/libs/missing.jar"), [0; 16]),
        vlie_salsa::BinaryArchive::Unreadable
    );
    assert_eq!(binary_reads.load(std::sync::atomic::Ordering::Relaxed), 1);
    assert_eq!(reader.open_archive_count(), 0);
    let mut archive = rebuilt_view
        .reader()
        .open_archive(std::path::Path::new("/libs/sources.jar"))
        .unwrap();
    let mut text = String::new();
    std::io::Read::read_to_string(&mut archive.open_index(0).unwrap(), &mut text).unwrap();
    assert_eq!(text, "class A {}");
    assert_eq!(reader.read_index_count(), 1);
    assert!(n.workspace_handle().is_some());
    assert_eq!(
        n.language_versions().unwrap().detected_compiler(n),
        Some(vlie_core::JavaVersion::V25),
    );
    assert_eq!(n.rename_options(), rename_options);
    assert_eq!(n.extract_local_options(), extract_options);
    let assignments = n.module_assignments().unwrap();
    assert_eq!(assignments.by_file(n).get(&file), Some(&module));
    assert_eq!(assignments.declared_modules(n).get(&module), Some(&module));
    assert!(assignments.generated_roots(n).contains("out/generated"));
    assert!(assignments.workspace_roots(n).contains("/w"));
    assert!(n.file_compilations().unwrap().tests(n).contains(&test));
    assert!(n.completion_stats().is_some());
    assert!(
        n.classpath_completeness()
            .unwrap()
            .incomplete(n)
            .contains(&file)
    );
    assert!(n.default_build().unwrap().unbuilt(n).contains(&file));
    assert!(n.module_placements().is_some());
    assert_eq!(
        n.source_paths().unwrap().default(n).as_deref(),
        Some(&[module.clone()][..])
    );
    let paths = n.source_paths().unwrap();
    assert_eq!(paths.by_compilation(n), &own_source_paths);
    // An explicit absence isn't the module's source path.
    assert_eq!(paths.entries_of_compilation(n, &test), None);
    let options = n.compiler_options().unwrap();
    assert!(options.unpinned_compilations(n).contains(&test));
    assert!(options.unpinned_modules(n).contains(&test.module));
    assert_eq!(options.model_module_id(n, "root::m"), "m");
    assert_eq!(n.file_compilations().unwrap().jar_releases(n)[&test], 17);
    assert!(n.external_diagnostics().is_some());
    let config = n.diagnostics_config().unwrap();
    assert!(config.disabled_rules(n).contains("J03001"));
    assert!(!config.lint_enabled(n));
    assert!(config.lint_generated(n));
    assert_eq!(
        config
            .rule_params(n)
            .get("J60001")
            .and_then(|params| params.get("max")),
        Some(&vlie_diagnostics::RuleParamValue::Int(120))
    );
    assert_eq!(config.group_overrides(n).get(&unused_group), Some(&None));
    assert_eq!(config.path_lints(n), &path_lints);
    assert_eq!(config.baseline(n).as_deref(), Some(baseline.as_ref()));
    assert!(n.active_extensions().enable.contains(&module));
    assert_eq!(n.extension_config_files().unwrap().root(n), &module);
}

/// ADR-0871: every clone of a database counts as an outstanding
/// snapshot until it drops.
#[test]
fn clones_count_as_outstanding_snapshots() {
    let db = database();
    assert_eq!(db.outstanding_snapshots(), 0);
    let snapshot = db.clone();
    assert_eq!(db.outstanding_snapshots(), 1);
    drop(snapshot);
    assert_eq!(db.outstanding_snapshots(), 0);
}

#[salsa::tracked(returns(copy))]
fn read_rebuilt_high_singletons_inner(db: &dyn Db) -> usize {
    let jars = db.classpath().map_or(0, |cp| cp.jars(db).len());
    let files = db.workspace().map_or(0, |w| w.files(db).len());
    let lv = db.language_versions().map_or(0, |v| v.overrides(db).len());
    let ma = db.module_assignments().map_or(0, |m| m.by_file(db).len());
    let fc = db.file_compilations().map_or(0, |f| f.by_file(db).len());
    let cc = db
        .classpath_completeness()
        .map_or(0, |c| c.incomplete(db).len());
    let def = db.default_build().map_or(0, |d| d.unbuilt(db).len());
    let mp = db.module_placements().map_or(0, |p| p.by_file(db).len());
    let sp = db.source_paths().map_or(0, |s| s.files(db).len());
    let co = db.compiler_options().map_or(0, |o| o.by_module(db).len());
    let ext = db.external_diagnostics().map_or(0, |e| e.entries(db).len());
    jars + files + lv + ma + fc + cc + def + mp + sp + co + ext
}

#[salsa::tracked(returns(copy))]
fn read_rebuilt_high_singletons(db: &dyn Db) -> usize {
    read_rebuilt_high_singletons_inner(db)
}

#[salsa::tracked(returns(copy))]
fn read_rebuilt_medium_singletons_inner(db: &dyn Db) -> usize {
    let rules = db
        .diagnostics_configs()
        .first()
        .map_or(0, |(_, cfg)| cfg.disabled_rules(db).len());
    let ext_cfg = db.extension_config_files().map_or(0, |e| e.files(db).len());
    let stats = db
        .completion_stats()
        .map_or(0, |s| s.counts(db).overall.len());
    rules + ext_cfg + stats
}

#[salsa::tracked(returns(copy))]
fn read_rebuilt_medium_singletons(db: &dyn Db) -> usize {
    read_rebuilt_medium_singletons_inner(db)
}

/// Rebuilt singleton inputs keep HIGH vs MEDIUM durability so LOW writes
/// take Salsa's fast path for both tiers, while MEDIUM writes revalidate
/// MEDIUM singletons without revalidating HIGH singletons.
#[test]
fn rebuilt_singleton_inputs_keep_durability_fast_path() {
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::atomic::AtomicUsize;

    let mut db = database();
    db.set_classpath(ClasspathInput::new(&db, Arc::from([])));
    db.set_language_versions(LanguageVersions::new(
        &db,
        BTreeMap::new(),
        vlie_core::TargetVersions::default(),
    ));
    db.set_module_assignments(ModuleAssignments::new(
        &db,
        BTreeMap::new(),
        BTreeMap::new(),
    ));
    db.set_file_compilations(FileCompilations::new(&db, BTreeMap::new(), BTreeMap::new()));
    db.set_classpath_completeness(ClasspathCompleteness::new(&db, BTreeSet::new()));
    db.set_default_build(DefaultBuild::new(&db, BTreeSet::new()));
    db.set_module_placements(ModulePlacements::new(&db, BTreeMap::new()));
    db.set_source_paths(SourcePaths::new(
        &db,
        BTreeMap::new(),
        None,
        BTreeSet::new(),
    ));
    db.set_compiler_options(CompilerOptions::new(
        &db,
        BTreeMap::new(),
        BTreeMap::new(),
        Arc::default(),
        BTreeMap::new(),
        Arc::from([]),
    ));
    db.set_external_diagnostics(ExternalDiagnostics::new(&db, Arc::from([]), Arc::from([])));
    db.set_diagnostics_config(DiagnosticsConfig::new(
        &db,
        BTreeSet::new(),
        BTreeSet::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        true,
        None,
        None,
    ));
    db.set_extension_config_files(ExtensionConfigFiles::new(
        &db,
        smol_str::SmolStr::new("/w"),
        Arc::from([]),
        Arc::from([]),
    ));
    db.set_completion_stats(CompletionStats::new(&db, Arc::default()));

    let validated = Arc::new(AtomicUsize::new(0));
    let mut rebuilt = db.rebuild_into(VlieDatabase::with_validation_count(validated.clone()));
    assert_eq!(read_rebuilt_high_singletons(&rebuilt), 2);
    assert_eq!(read_rebuilt_medium_singletons(&rebuilt), 0);

    // LOW write: both HIGH and MEDIUM singletons take the fast path (delta == 1).
    salsa::Database::synthetic_write(&mut rebuilt, Durability::LOW);
    let before_high = validated.load(Ordering::Relaxed);
    assert_eq!(read_rebuilt_high_singletons(&rebuilt), 2);
    assert_eq!(
        validated.load(Ordering::Relaxed) - before_high,
        1,
        "HIGH singletons must take durability fast path on LOW write"
    );
    let before_med = validated.load(Ordering::Relaxed);
    assert_eq!(read_rebuilt_medium_singletons(&rebuilt), 0);
    assert_eq!(
        validated.load(Ordering::Relaxed) - before_med,
        1,
        "MEDIUM singletons must take durability fast path on LOW write"
    );

    // MEDIUM write: HIGH singletons stay on fast path (delta == 1), while
    // MEDIUM singletons revalidate through their inner memo (delta == 2).
    salsa::Database::synthetic_write(&mut rebuilt, Durability::MEDIUM);
    let before_high = validated.load(Ordering::Relaxed);
    assert_eq!(read_rebuilt_high_singletons(&rebuilt), 2);
    assert_eq!(
        validated.load(Ordering::Relaxed) - before_high,
        1,
        "HIGH singletons must stay on durability fast path on MEDIUM write"
    );
    let before_med = validated.load(Ordering::Relaxed);
    assert_eq!(read_rebuilt_medium_singletons(&rebuilt), 0);
    assert_eq!(
        validated.load(Ordering::Relaxed) - before_med,
        2,
        "MEDIUM singletons must revalidate on MEDIUM write"
    );
}

/// Rebuilding a file whose `raw_undecodable` was lowered to `LOW` while
/// `text` stayed `MEDIUM` preserves its conservative `LOW` durability so a
/// subsequent raise restores every field.
#[test]
fn a_rebuild_preserves_mixed_tier_conservative_file_durability() {
    let mut db = VlieDatabase::new();
    let file_id = FileId::new(20);
    let text: Arc<str> = Arc::from("a\u{fffd}b");
    let undec = Some(Arc::new(vlie_core::Undecodable {
        encoding: smol_str::SmolStr::new("UTF-8"),
        sequences: Box::from([vlie_core::UndecodableSequence {
            offset: 1,
            bytes: Box::from([0xFF].as_slice()),
        }]),
    }));
    vlie_salsa::apply_vfs_changes(
        &mut db,
        &[vlie_salsa::VfsChange::create(
            file_id,
            text.clone(),
            Language::Java,
            "Mixed.java".into(),
            Durability::MEDIUM,
        )
        .decoded_from_disk(undec)],
    );
    // Clearing undecodable at LOW leaves text at MEDIUM but lowers the
    // conservative recorded tier to LOW.
    vlie_salsa::apply_vfs_changes(
        &mut db,
        &[vlie_salsa::VfsChange::modify(
            file_id,
            text.clone(),
            Durability::LOW,
        )],
    );
    assert_eq!(db.file_durability(file_id), Some(Durability::LOW));

    let mut rebuilt = db.rebuild_into(VlieDatabase::new());
    assert_eq!(rebuilt.file_durability(file_id), Some(Durability::LOW));
    assert!(
        rebuilt
            .lookup_file(file_id)
            .unwrap()
            .undecodable(&rebuilt)
            .is_none()
    );

    // Raising back to MEDIUM after rebuild updates the conservative tier.
    vlie_salsa::apply_vfs_changes(
        &mut rebuilt,
        &[vlie_salsa::VfsChange::modify(
            file_id,
            text,
            Durability::MEDIUM,
        )],
    );
    assert_eq!(rebuilt.file_durability(file_id), Some(Durability::MEDIUM));
}

#[salsa::tracked(returns(copy))]
fn panicking_query(db: &dyn Db, file: SourceFile) -> usize {
    if file.content(db).contains("BOOM") {
        panic!("simulated query failure");
    }
    file.content(db).len()
}

/// Rebuilding after a query panic preserves every open editor overlay's
/// text and `LOW` durability.
#[test]
fn a_rebuild_after_query_failure_preserves_editor_text() {
    let mut db = VlieDatabase::new();
    let editor_id = FileId::new(10);
    let editor_text = "class Editor { /* BOOM unsaved text */ }";
    vlie_salsa::apply_vfs_changes(
        &mut db,
        &[vlie_salsa::VfsChange::create(
            editor_id,
            Arc::from(editor_text),
            Language::Java,
            "src/Editor.java".into(),
            Durability::LOW,
        )],
    );
    let sf = db.lookup_file(editor_id).unwrap();
    // AssertUnwindSafe: only immutable `&db` and `Copy` handle `sf` are
    // captured; no mutable state is written before the panic and `rebuild_into`
    // reads only immutable input fields afterward.
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = panicking_query(&db, sf);
    }));
    assert!(panicked.is_err());

    let rebuilt = db.rebuild_into(VlieDatabase::new());
    let rebuilt_sf = rebuilt.lookup_file(editor_id).unwrap();
    assert_eq!(rebuilt_sf.content(&rebuilt).as_ref(), editor_text);
    assert_eq!(rebuilt.file_durability(editor_id), Some(Durability::LOW));
}
