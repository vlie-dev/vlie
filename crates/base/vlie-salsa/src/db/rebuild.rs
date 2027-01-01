// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A database rebuilt from another's inputs alone (ADR-0871).
//!
//! Salsa never evicts an interned value or a fixpoint memo, so a long-lived
//! database keeps every type it ever interned. The rebuild copies the inputs,
//! which are plain data keyed by [`FileId`], into a fresh database, and the
//! caller drops the old one with everything Salsa held for it.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use salsa::Durability;
use vlie_core::FileId;

use super::{Handles, VlieDatabase};
use crate::{
    ClasspathCompleteness, ClasspathInput, CompilerOptions, CompletionStats, DefaultBuild,
    DiagnosticsConfig, ExtensionConfigFiles, ExternalDiagnostics, FileCompilations,
    LanguageVersions, ModuleAssignments, ModulePlacements, SourceFile, SourcePaths, Workspace,
};

impl VlieDatabase {
    /// How many other handles on this database are alive: the snapshots and
    /// worker clones taken from it, each of which a write waits for.
    pub fn outstanding_snapshots(&self) -> usize {
        Arc::strong_count(&self.files) - 1
    }

    /// `fresh`, an empty database, given this one's inputs and nothing it
    /// computed: every source file under its [`FileId`] at the conservative
    /// durability recorded across its fields, every singleton input and the
    /// availability level. Queries on it answer as they do on this one,
    /// because Salsa computes every result from the inputs.
    ///
    /// Input handles belong to the storage that created them. Callers must
    /// resolve each handle in the returned database, using the stable file
    /// ids or the database's singleton accessors.
    ///
    /// The caller builds `fresh`, because a Salsa event callback, such as
    /// the one [`VlieDatabase::with_logs`] installs, moves into the storage
    /// and can't be copied out of this one.
    pub fn rebuild_into(&self, mut fresh: VlieDatabase) -> VlieDatabase {
        debug_assert!(fresh.files.is_empty(), "rebuild into an empty database");
        fresh.availability = Arc::new(AtomicU8::new(self.availability.load(Ordering::Acquire)));
        fresh.full_parse_observations = Arc::new((*self.full_parse_observations).clone());
        let mut files: Vec<(FileId, SourceFile, Durability)> = self
            .files
            .iter()
            .map(|entry| (*entry.key(), entry.value().file, entry.value().durability))
            .collect();
        // The rebuilt inputs take ids in file order, so two rebuilds of one
        // database lay out the same.
        files.sort_by_key(|(id, ..)| *id);
        for (id, old, durability) in files {
            vlie_runtime::cancellation::checkpoint();
            let file = SourceFile::builder(
                old.file_id(self),
                old.text(self).clone(),
                old.content_hash(self),
                old.language(self),
                old.path(self).clone(),
            )
            .reparse_base(old.reparse_base(self))
            .persisted(old.persisted(self))
            .raw_undecodable(old.raw_undecodable(self))
            .shared(old.shared(self))
            .collect_lowering_facts(old.collect_lowering_facts(self))
            .durability(durability)
            .new(&fresh);
            fresh.insert_file(id, file);
            fresh.set_file_durability(id, durability);
        }
        self.copy_singletons(&mut fresh);
        fresh.extension_host = Arc::clone(&self.extension_host);
        fresh.library_cache_lease = self.library_cache_lease.clone();
        fresh
    }

    /// Give `fresh` a copy of every singleton input this database has set.
    ///
    /// The copies go into one [`Handles::builder`] call, which takes every
    /// handle by position, so a handle added to [`Handles`] and not copied
    /// here fails to compile rather than vanishing in a rebuild. Each copy
    /// carries the durability matching how often it changes (`HIGH` for
    /// workspace/build-model/classpath inputs, `MEDIUM` for diagnostic
    /// configuration, extension configuration files, and completion stats),
    /// and the handles take `HIGH`, as [`VlieDatabase::from_storage`] gives
    /// them.
    fn copy_singletons(&self, fresh: &mut VlieDatabase) {
        let db = &*fresh;
        let handles = Handles::builder(
            self.classpath().map(|old| {
                ClasspathInput::builder(old.jars(self).clone())
                    .durability(Durability::HIGH)
                    .new(db)
            }),
            self.workspace_handle().map(|old| {
                Workspace::builder(old.files(self).clone())
                    .copy_keepers(old.copy_keepers(self).clone())
                    .durability(Durability::HIGH)
                    .new(db)
            }),
            self.language_versions().map(|old| {
                LanguageVersions::builder(old.overrides(self).clone(), old.default(self))
                    .detected_compiler(old.detected_compiler(self))
                    .durability(Durability::HIGH)
                    .new(db)
            }),
            self.module_assignments().map(|old| {
                ModuleAssignments::builder(
                    old.by_file(self).clone(),
                    old.dependencies(self).clone(),
                )
                .declared_modules(old.declared_modules(self).clone())
                .generated_roots(old.generated_roots(self).clone())
                .workspace_roots(old.workspace_roots(self).clone())
                .durability(Durability::HIGH)
                .new(db)
            }),
            self.file_compilations().map(|old| {
                FileCompilations::builder(old.by_file(self).clone(), old.compilations(self).clone())
                    .tests(old.tests(self).clone())
                    .jar_releases(old.jar_releases(self).clone())
                    .durability(Durability::HIGH)
                    .new(db)
            }),
            self.completion_stats().map(|old| {
                CompletionStats::builder(old.counts(self).clone())
                    .durability(Durability::MEDIUM)
                    .new(db)
            }),
            self.classpath_completeness().map(|old| {
                ClasspathCompleteness::builder(old.incomplete(self).clone())
                    .durability(Durability::HIGH)
                    .new(db)
            }),
            self.default_build().map(|old| {
                DefaultBuild::builder(old.unbuilt(self).clone())
                    .durability(Durability::HIGH)
                    .new(db)
            }),
            self.module_placements().map(|old| {
                ModulePlacements::builder(old.by_file(self).clone())
                    .durability(Durability::HIGH)
                    .new(db)
            }),
            self.source_paths().map(|old| {
                SourcePaths::builder(
                    old.by_module(self).clone(),
                    old.default(self).clone(),
                    old.files(self).clone(),
                )
                .by_compilation(old.by_compilation(self).clone())
                .durability(Durability::HIGH)
                .new(db)
            }),
            self.compiler_options().map(|old| {
                CompilerOptions::builder(
                    old.by_module(self).clone(),
                    old.by_compilation(self).clone(),
                    old.default(self).clone(),
                    old.descriptors(self).clone(),
                    old.processor_archives(self).clone(),
                )
                .unpinned_compilations(old.unpinned_compilations(self).clone())
                .unpinned_modules(old.unpinned_modules(self).clone())
                .module_names(old.module_names(self).clone())
                .durability(Durability::HIGH)
                .new(db)
            }),
            self.external_diagnostics().map(|old| {
                ExternalDiagnostics::builder(
                    old.entries(self).clone(),
                    old.generated_classes(self).clone(),
                )
                .durability(Durability::HIGH)
                .new(db)
            }),
            self.diagnostics_configs()
                .iter()
                .map(|(root, old)| {
                    let config = DiagnosticsConfig::builder(
                        old.disabled_rules(self).clone(),
                        old.disabled_categories(self).clone(),
                        old.severity_overrides(self).clone(),
                        old.category_overrides(self).clone(),
                        old.lint_enabled(self),
                        old.lint_default_severity(self),
                        old.min_severity(self),
                    )
                    .lint_generated(old.lint_generated(self))
                    .rule_params(old.rule_params(self).clone())
                    .group_overrides(old.group_overrides(self).clone())
                    .path_lints(old.path_lints(self).clone())
                    .baseline(old.baseline(self))
                    .durability(Durability::MEDIUM)
                    .new(db);
                    (root.clone(), config)
                })
                .collect(),
            self.active_extensions().clone(),
            None,
            self.rename_options(),
            self.extract_local_options(),
        )
        .durability(Durability::HIGH)
        .new(db);
        fresh.handles = Some(handles);
        // The extension configuration files are the one handle set at
        // `MEDIUM`, so it goes through its own setter.
        if let Some(old) = self.extension_config_files() {
            let new = ExtensionConfigFiles::builder(
                old.root(self).clone(),
                old.files(self).clone(),
                old.imported(self).clone(),
            )
            .durability(Durability::MEDIUM)
            .new(&*fresh);
            fresh.set_extension_config_files(new);
        }
    }
}

#[cfg(test)]
mod tests {
    use salsa::Setter;
    use vlie_core::{ContentHash, Language};

    use super::*;
    use crate::{AvailabilityLevel, Db};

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
                crate::SourceText::from(text),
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
        .map(|(id, path, durability)| crate::VfsChange::Create {
            file_id: id,
            content: Arc::from("class A {}"),
            language: Language::Java,
            path: path.into(),
            durability,
            undecodable: None,
        });
        crate::apply_vfs_changes(&mut db, &changes);
        crate::apply_vfs_changes(
            &mut db,
            &[crate::VfsChange::modify(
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
            .to(crate::SourceText::from("class Longer {}"));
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
        db.set_classpath(ClasspathInput::new(&db, Arc::from([])));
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
        let test = crate::CompilationId {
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
            Arc::new(crate::UsageCounts::default()),
        ));
        db.set_classpath_completeness(ClasspathCompleteness::new(&db, BTreeSet::from([file])));
        db.set_default_build(DefaultBuild::new(&db, BTreeSet::from([file])));
        db.set_module_placements(ModulePlacements::new(&db, BTreeMap::new()));
        let own_source_paths = BTreeMap::from([
            (
                crate::CompilationId {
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
            crate::Baseline::new(std::path::Path::new("/w"), std::path::Path::new("/w"));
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
        crate::apply_vfs_changes(
            &mut db,
            &[crate::VfsChange::create(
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
        crate::apply_vfs_changes(
            &mut db,
            &[crate::VfsChange::modify(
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
        crate::apply_vfs_changes(
            &mut rebuilt,
            &[crate::VfsChange::modify(file_id, text, Durability::MEDIUM)],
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
        crate::apply_vfs_changes(
            &mut db,
            &[crate::VfsChange::create(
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
}
