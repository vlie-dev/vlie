// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A database rebuilt from another's inputs alone (ADR-0871).
//!
//! Salsa never evicts an interned value or a fixpoint memo, so a long-lived
//! database keeps every type it ever interned. The rebuild copies the inputs,
//! which are plain data keyed by [`FileId`](vlie_core::FileId), into a fresh database, and the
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
                    .library_sources(old.library_sources(self).clone())
                    .library_binaries(old.library_binaries(self).clone())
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
