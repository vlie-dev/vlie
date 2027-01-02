// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! VlieDatabase struct and Db trait implementation.

mod rebuild;

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use dashmap::DashMap;
use parking_lot::Mutex;
use salsa::{Database, Setter};
use smol_str::SmolStr;
use vlie_core::FileId;

use crate::{
    AvailabilityLevel, ClasspathCompleteness, ClasspathInput, CompilerOptions, CompletionStats,
    DefaultBuild, DiagnosticsConfig, FileCompilations, LanguageVersions, ModuleAssignments,
    ModulePlacements, SourceFile, SourcePaths, Workspace,
};

/// A source file's input handle and the conservative minimum durability across
/// its fields. Salsa keeps each field's durability only to report writes and
/// gives no way to read it back, so the database records the conservative tier
/// here for VFS durability raises and database rebuilds.
#[derive(Copy, Clone)]
struct FileSlot {
    file: SourceFile,
    durability: salsa::Durability,
}

#[salsa::db]
pub struct VlieDatabase {
    storage: salsa::Storage<Self>,
    call: Option<Arc<crate::CallCancellation>>,
    files: Arc<DashMap<FileId, FileSlot>>,
    availability: Arc<AtomicU8>,
    full_parse_observations: Arc<crate::FullParseObservations>,
    /// The handles of the singleton inputs, which every database built by
    /// [`VlieDatabase::from_storage`] has.
    handles: Option<Handles>,
    extension_host: Arc<dyn crate::ExtensionHost>,
    /// Salsa revision in which a lazy source-text load detected a stale hash
    /// or load failure, so concurrent workers observing `PropagatedPanic` in
    /// the same revision classify it as a cancellation rather than a panic.
    stale_load_revision: Arc<Mutex<Option<salsa::Revision>>>,
    /// Opaque library-cache lease kept alive while this database and its
    /// snapshots remain live.
    library_cache_lease: Option<Arc<dyn std::any::Any + Send + Sync>>,
    /// Optional in-memory class-archive reader port used instead of disk
    /// archive reads when a classpath entry matches.
    class_archive_reader: Option<Arc<dyn crate::ClassArchiveReader>>,
}

/// The handles of the database's singleton inputs, each `None` until set.
///
/// They live in a Salsa input of their own, so a query that reads a handle,
/// or reads that it isn't set yet, depends on it and runs again when the
/// handle is set or replaced (REQ-0400). Held in plain fields, a query that
/// ran before indexing set the workspace kept its empty answer for the whole
/// session. The handles change only when the workspace loads, so they're
/// `HIGH` durability, and a keystroke never revalidates what reads them.
#[salsa::input]
struct Handles {
    #[returns(copy)]
    classpath: Option<ClasspathInput>,
    #[returns(copy)]
    workspace: Option<Workspace>,
    #[returns(copy)]
    language_versions: Option<LanguageVersions>,
    #[returns(copy)]
    module_assignments: Option<ModuleAssignments>,
    #[returns(copy)]
    file_compilations: Option<FileCompilations>,
    #[returns(copy)]
    completion_stats: Option<CompletionStats>,
    #[returns(copy)]
    classpath_completeness: Option<ClasspathCompleteness>,
    #[returns(copy)]
    default_build: Option<DefaultBuild>,
    #[returns(copy)]
    module_placements: Option<ModulePlacements>,
    #[returns(copy)]
    source_paths: Option<SourcePaths>,
    #[returns(copy)]
    compiler_options: Option<CompilerOptions>,
    #[returns(copy)]
    external_diagnostics: Option<crate::ExternalDiagnostics>,
    #[returns(ref)]
    diagnostics_configs: Vec<(SmolStr, DiagnosticsConfig)>,
    #[returns(ref)]
    active_extensions: crate::ActiveExtensions,
    #[returns(copy)]
    extension_config_files: Option<crate::ExtensionConfigFiles>,
    #[returns(copy)]
    rename_options: vlie_core::config_defaults::RenameOptions,
    #[returns(copy)]
    extract_local_options: vlie_core::config_defaults::ExtractLocalOptions,
    #[returns(copy)]
    class_archive_reader_id: crate::ClassArchiveReaderId,
}

impl VlieDatabase {
    /// Creates an empty database at [`AvailabilityLevel::Lexical`].
    pub fn new() -> Self {
        Self::from_storage(salsa::Storage::new(None))
    }

    /// Creates a database that records each executed query event in `logs`.
    pub fn with_logs(logs: Arc<Mutex<Option<Vec<String>>>>) -> Self {
        Self::from_storage(salsa::Storage::new(Some(Box::new({
            move |event| {
                let mut guard = logs.lock();
                if let Some(logs) = guard.as_mut()
                    && let salsa::EventKind::WillExecute { .. } = event.kind
                {
                    logs.push(format!("Event: {event:?}"));
                }
            }
        }))))
    }

    /// Install a deterministic parse-duration measurement before parsing, for tests.
    pub fn set_parse_observations(&mut self, observations: crate::FullParseObservations) {
        self.full_parse_observations = Arc::new(observations);
    }

    /// A database that counts in `validated` each memo Salsa confirms
    /// through its inputs, which a memo whose inputs a revision's writes
    /// can't have touched, by durability, never needs.
    pub fn with_validation_count(validated: Arc<std::sync::atomic::AtomicUsize>) -> Self {
        Self::from_storage(salsa::Storage::new(Some(Box::new(move |event| {
            if let salsa::EventKind::DidValidateMemoizedValue { .. } = event.kind {
                validated.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }))))
    }

    /// A database that calls `hook` with each Salsa event, which lets a test
    /// act, such as by cancelling, at a point inside a query.
    pub fn with_event_hook(hook: impl Fn(salsa::Event) + Send + Sync + 'static) -> Self {
        Self::from_storage(salsa::Storage::new(Some(Box::new(hook))))
    }

    /// A database over `storage`, with every singleton handle unset.
    fn from_storage(storage: salsa::Storage<Self>) -> Self {
        let mut db = Self {
            storage,
            call: None,
            files: Arc::new(DashMap::new()),
            availability: Arc::new(AtomicU8::new(AvailabilityLevel::Lexical as u8)),
            full_parse_observations: Arc::new(crate::FullParseObservations::default()),
            handles: None,
            extension_host: Arc::new(vlie_extension_abi::NoExtensions),
            stale_load_revision: Arc::new(Mutex::new(None)),
            library_cache_lease: None,
            class_archive_reader: None,
        };
        let handles = Handles::builder(
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            Vec::new(),
            crate::ActiveExtensions::default(),
            None,
            Default::default(),
            Default::default(),
            crate::ClassArchiveReaderId::NONE,
        )
        .durability(salsa::Durability::HIGH)
        .new(&db);
        db.handles = Some(handles);
        db.set_call(crate::CallCancellation::current());
        db
    }

    /// Associate this handle and its future clones with the current call.
    pub fn set_call(&mut self, call: Option<Arc<crate::CallCancellation>>) {
        if let Some(call) = &call {
            call.attach(self);
        }
        self.call = call;
    }

    /// The singleton handles, set by [`VlieDatabase::from_storage`].
    fn handles(&self) -> Option<Handles> {
        self.handles
    }

    /// Evicts LRU-bounded query memos beyond their configured capacities.
    pub fn gc_sweep(&mut self) {
        self.trigger_lru_eviction();
    }

    /// Looks up the registered [`SourceFile`] input for `id`, if present.
    pub fn lookup_file(&self, id: FileId) -> Option<crate::SourceFile> {
        self.files.get(&id).map(|entry| entry.value().file)
    }

    /// The conservative minimum durability recorded across `id`'s fields
    /// (`LOW`, Salsa's default, until [`VlieDatabase::set_file_durability`]
    /// says otherwise), or `None` for a file the database doesn't hold.
    pub fn file_durability(&self, id: FileId) -> Option<salsa::Durability> {
        self.files.get(&id).map(|entry| entry.value().durability)
    }

    /// Returns the current [`AvailabilityLevel`] of the database.
    ///
    /// Salsa doesn't track this read, so only code outside a tracked query
    /// may branch on it. [`crate::Db`] leaves it out for that reason.
    pub fn availability(&self) -> AvailabilityLevel {
        AvailabilityLevel::from_u8(self.availability.load(Ordering::Acquire))
    }

    /// Registers `file` under `id` at `LOW`, the durability
    /// [`SourceFile::new`] gives a new handle, until
    /// [`VlieDatabase::set_file_durability`] records its first write.
    pub fn insert_file(&mut self, id: FileId, file: crate::SourceFile) {
        self.files.insert(
            id,
            FileSlot {
                file,
                durability: salsa::Durability::LOW,
            },
        );
    }

    /// Records the conservative minimum durability across `id`'s fields, used
    /// to trigger full-field durability raises and to rebuild `SourceFile`s.
    pub fn set_file_durability(&mut self, id: FileId, durability: salsa::Durability) {
        if let Some(mut slot) = self.files.get_mut(&id) {
            slot.durability = durability;
        }
    }

    /// Removes `id` from the file map and discards its parse observations.
    pub fn remove_file(&mut self, id: &FileId) {
        self.files.remove(id);
        self.full_parse_observations.remove(*id);
    }

    /// Advance availability to `level`. Ignores the call if `level` is below the current value.
    ///
    /// Availability is monotonic: it only ever increases (`SPC-0110`), because request
    /// handlers gate features on the current level and assume it stays >= what they observed.
    pub fn set_availability(&mut self, level: AvailabilityLevel) {
        let new = level.as_u8();
        let mut current = self.availability.load(Ordering::Relaxed);
        loop {
            if new <= current {
                return;
            }
            match self.availability.compare_exchange_weak(
                current,
                new,
                Ordering::Release,
                Ordering::Relaxed,
            ) {
                Ok(_) => return,
                Err(actual) => current = actual,
            }
        }
    }

    /// Monotonic identity of the installed [`crate::ClassArchiveReader`].
    pub fn class_archive_reader_id(&self) -> crate::ClassArchiveReaderId {
        self.handles()
            .map_or(crate::ClassArchiveReaderId::NONE, |handles| {
                handles.class_archive_reader_id(self)
            })
    }

    /// Install, replace, or clear an in-memory class-archive reader port on
    /// this database (preserved across clones and rebuilds).
    ///
    /// Writes a new [`crate::ClassArchiveReaderId`] into Salsa's
    /// `HIGH`-durability handles before swapping the local reader, cancelling
    /// outstanding snapshots and invalidating warm archive queries.
    pub fn set_class_archive_reader(&mut self, reader: Option<Arc<dyn crate::ClassArchiveReader>>) {
        if let Some(handles) = self.handles() {
            let next_id = if reader.is_some() {
                crate::ClassArchiveReaderId::next()
            } else {
                crate::ClassArchiveReaderId::NONE
            };
            if handles.class_archive_reader_id(self) != next_id {
                handles
                    .set_class_archive_reader_id(self)
                    .with_durability(salsa::Durability::HIGH)
                    .to(next_id);
                self.class_archive_reader = reader;
            }
        }
    }

    /// Returns the stored classpath input, if one has been set.
    pub fn classpath(&self) -> Option<ClasspathInput> {
        self.handles()?.classpath(self)
    }

    /// Store the classpath input handle in the database.
    pub fn set_classpath(&mut self, classpath: ClasspathInput) {
        if let Some(handles) = self.handles() {
            handles
                .set_classpath(self)
                .with_durability(salsa::Durability::HIGH)
                .to(Some(classpath));
        }
    }

    /// Returns the stored workspace input, if one has been set.
    pub fn workspace_handle(&self) -> Option<Workspace> {
        self.handles()?.workspace(self)
    }

    /// Store or replace the workspace input singleton.
    pub fn set_workspace_handle(&mut self, w: Workspace) {
        if let Some(handles) = self.handles() {
            handles
                .set_workspace(self)
                .with_durability(salsa::Durability::HIGH)
                .to(Some(w));
        }
    }

    /// Returns the stored language-versions input handle, if one has been set.
    pub fn language_versions(&self) -> Option<LanguageVersions> {
        self.handles()?.language_versions(self)
    }

    /// Store the language-versions input handle in the database.
    pub fn set_language_versions(&mut self, versions: LanguageVersions) {
        if let Some(handles) = self.handles() {
            handles
                .set_language_versions(self)
                .with_durability(salsa::Durability::HIGH)
                .to(Some(versions));
        }
    }

    /// The options consulted by a workspace rename.
    pub fn rename_options(&self) -> vlie_core::config_defaults::RenameOptions {
        self.handles()
            .map_or_else(Default::default, |handles| handles.rename_options(self))
    }

    /// Apply workspace rename configuration.
    pub fn set_rename_options(&mut self, options: vlie_core::config_defaults::RenameOptions) {
        if let Some(handles) = self.handles()
            && handles.rename_options(self) != options
        {
            handles
                .set_rename_options(self)
                .with_durability(salsa::Durability::HIGH)
                .to(options);
        }
    }

    /// The options consulted by an extract-local refactoring.
    pub fn extract_local_options(&self) -> vlie_core::config_defaults::ExtractLocalOptions {
        self.handles().map_or_else(Default::default, |handles| {
            handles.extract_local_options(self)
        })
    }

    /// Apply extract-local refactoring configuration.
    pub fn set_extract_local_options(
        &mut self,
        options: vlie_core::config_defaults::ExtractLocalOptions,
    ) {
        if let Some(handles) = self.handles()
            && handles.extract_local_options(self) != options
        {
            handles
                .set_extract_local_options(self)
                .with_durability(salsa::Durability::HIGH)
                .to(options);
        }
    }

    /// Returns the stored module-assignments input handle, if one has been set.
    pub fn module_assignments(&self) -> Option<ModuleAssignments> {
        self.handles()?.module_assignments(self)
    }

    /// Store the module-assignments input handle in the database.
    pub fn set_module_assignments(&mut self, assignments: ModuleAssignments) {
        if let Some(handles) = self.handles() {
            handles
                .set_module_assignments(self)
                .with_durability(salsa::Durability::HIGH)
                .to(Some(assignments));
        }
    }

    /// Returns the stored file-compilations input handle, if one has been set.
    pub fn file_compilations(&self) -> Option<FileCompilations> {
        self.handles()?.file_compilations(self)
    }

    /// Store the file-compilations input handle in the database.
    pub fn set_file_compilations(&mut self, compilations: FileCompilations) {
        if let Some(handles) = self.handles() {
            handles
                .set_file_compilations(self)
                .with_durability(salsa::Durability::HIGH)
                .to(Some(compilations));
        }
    }

    /// Returns the stored usage-counts input handle, if one has been set.
    pub fn completion_stats(&self) -> Option<CompletionStats> {
        self.handles()?.completion_stats(self)
    }

    /// Store the usage-counts input handle in the database.
    pub fn set_completion_stats(&mut self, stats: CompletionStats) {
        if let Some(handles) = self.handles() {
            handles
                .set_completion_stats(self)
                .with_durability(salsa::Durability::HIGH)
                .to(Some(stats));
        }
    }

    /// Returns the stored classpath-completeness input handle, if one has been set.
    pub fn classpath_completeness(&self) -> Option<ClasspathCompleteness> {
        self.handles()?.classpath_completeness(self)
    }

    /// Store the classpath-completeness input handle in the database.
    pub fn set_classpath_completeness(&mut self, completeness: ClasspathCompleteness) {
        if let Some(handles) = self.handles() {
            handles
                .set_classpath_completeness(self)
                .with_durability(salsa::Durability::HIGH)
                .to(Some(completeness));
        }
    }

    /// Returns the stored default-build input handle, if one has been set.
    pub fn default_build(&self) -> Option<DefaultBuild> {
        self.handles()?.default_build(self)
    }

    /// Store the default-build input handle in the database.
    pub fn set_default_build(&mut self, default_build: DefaultBuild) {
        if let Some(handles) = self.handles() {
            handles
                .set_default_build(self)
                .with_durability(salsa::Durability::HIGH)
                .to(Some(default_build));
        }
    }

    /// Returns the stored module-placements input handle, if one has been set.
    pub fn module_placements(&self) -> Option<ModulePlacements> {
        self.handles()?.module_placements(self)
    }

    /// Store the module-placements input handle in the database.
    pub fn set_module_placements(&mut self, placements: ModulePlacements) {
        if let Some(handles) = self.handles() {
            handles
                .set_module_placements(self)
                .with_durability(salsa::Durability::HIGH)
                .to(Some(placements));
        }
    }

    /// Returns the stored source-paths input handle, if one has been set.
    pub fn source_paths(&self) -> Option<SourcePaths> {
        self.handles()?.source_paths(self)
    }

    /// Store the source-paths input handle in the database.
    pub fn set_source_paths(&mut self, paths: SourcePaths) {
        if let Some(handles) = self.handles() {
            handles
                .set_source_paths(self)
                .with_durability(salsa::Durability::HIGH)
                .to(Some(paths));
        }
    }

    /// Returns the stored compiler-options input handle, if one has been set.
    pub fn compiler_options(&self) -> Option<CompilerOptions> {
        self.handles()?.compiler_options(self)
    }

    /// Store the compiler-options input handle in the database.
    pub fn set_compiler_options(&mut self, options: CompilerOptions) {
        if let Some(handles) = self.handles() {
            handles
                .set_compiler_options(self)
                .with_durability(salsa::Durability::HIGH)
                .to(Some(options));
        }
    }

    /// Returns the stored outside-diagnostics input handle, if one has been set.
    pub fn external_diagnostics(&self) -> Option<crate::ExternalDiagnostics> {
        self.handles()?.external_diagnostics(self)
    }

    /// Store the outside-diagnostics input handle in the database.
    pub fn set_external_diagnostics(&mut self, diagnostics: crate::ExternalDiagnostics) {
        if let Some(handles) = self.handles() {
            handles
                .set_external_diagnostics(self)
                .with_durability(salsa::Durability::HIGH)
                .to(Some(diagnostics));
        }
    }

    /// The fallback diagnostic configuration, also used by single-project CLI callers.
    pub fn diagnostics_config(&self) -> Option<DiagnosticsConfig> {
        self.diagnostics_configs()
            .first()
            .map(|(_, config)| *config)
    }

    /// The folder configurations in workspace order, with the first as fallback.
    pub fn diagnostics_configs(&self) -> &[(SmolStr, DiagnosticsConfig)] {
        self.handles()
            .map_or(&[], |handles| handles.diagnostics_configs(self))
    }

    /// Install one configuration for a single-project analysis.
    pub fn set_diagnostics_config(&mut self, config: DiagnosticsConfig) {
        self.set_diagnostics_configs(vec![(SmolStr::default(), config)]);
    }

    /// Replace the ordered folder configuration handles, keyed by canonical logical paths.
    pub fn set_diagnostics_configs(&mut self, configs: Vec<(SmolStr, DiagnosticsConfig)>) {
        if let Some(handles) = self.handles() {
            handles
                .set_diagnostics_configs(self)
                .with_durability(salsa::Durability::HIGH)
                .to(configs);
        }
    }

    /// The structural extension identities and activation configuration.
    pub fn active_extensions(&self) -> &crate::ActiveExtensions {
        static EMPTY: std::sync::LazyLock<crate::ActiveExtensions> =
            std::sync::LazyLock::new(crate::ActiveExtensions::default);
        self.handles()
            .map_or(&*EMPTY, |handles| handles.active_extensions(self))
    }

    /// Install a host and its structural identities together. The Salsa write
    /// cancels outstanding snapshots before replacing the local host.
    pub fn set_extension_host(
        &mut self,
        host: Arc<dyn crate::ExtensionHost>,
        enable: std::collections::BTreeSet<smol_str::SmolStr>,
        disable: std::collections::BTreeSet<smol_str::SmolStr>,
    ) {
        if let Some(handles) = self.handles() {
            let active = crate::ActiveExtensions {
                extensions: Arc::from(host.extensions()),
                enable,
                disable,
            };
            if handles.active_extensions(self) != &active {
                handles
                    .set_active_extensions(self)
                    .with_durability(salsa::Durability::HIGH)
                    .to(active);
                self.extension_host = host;
            }
        }
    }

    /// Returns the stored extension configuration files input, if one has
    /// been set.
    pub fn extension_config_files(&self) -> Option<crate::ExtensionConfigFiles> {
        self.handles()?.extension_config_files(self)
    }

    /// Store the extension configuration files input handle.
    pub fn set_extension_config_files(&mut self, files: crate::ExtensionConfigFiles) {
        if let Some(handles) = self.handles() {
            handles
                .set_extension_config_files(self)
                .with_durability(salsa::Durability::MEDIUM)
                .to(Some(files));
        }
    }
}

impl Default for VlieDatabase {
    fn default() -> Self {
        Self::new()
    }
}

#[salsa::db]
impl salsa::Database for VlieDatabase {}

#[salsa::db]
impl crate::Db for VlieDatabase {
    fn call_cancelled(&self) -> bool {
        self.call.as_ref().is_some_and(|call| call.is_cancelled())
    }

    fn mark_stale_load(&self) {
        let rev = salsa::plumbing::current_revision(self);
        *self.stale_load_revision.lock() = Some(rev);
    }

    fn has_stale_load(&self) -> bool {
        let rev = salsa::plumbing::current_revision(self);
        *self.stale_load_revision.lock() == Some(rev)
    }

    fn lookup_file(&self, id: FileId) -> Option<SourceFile> {
        VlieDatabase::lookup_file(self, id)
    }

    fn full_parse_observations(&self) -> &crate::FullParseObservations {
        &self.full_parse_observations
    }

    fn insert_file(&mut self, id: FileId, file: SourceFile) {
        VlieDatabase::insert_file(self, id, file);
    }

    fn file_durability(&self, id: FileId) -> Option<salsa::Durability> {
        VlieDatabase::file_durability(self, id)
    }

    fn set_file_durability(&mut self, id: FileId, durability: salsa::Durability) {
        VlieDatabase::set_file_durability(self, id, durability);
    }

    fn remove_file(&mut self, id: &FileId) {
        VlieDatabase::remove_file(self, id);
    }

    fn workspace(&self) -> Option<Workspace> {
        VlieDatabase::workspace_handle(self)
    }

    fn set_workspace(&mut self, w: Workspace) {
        VlieDatabase::set_workspace_handle(self, w);
    }

    fn rename_options(&self) -> vlie_core::config_defaults::RenameOptions {
        VlieDatabase::rename_options(self)
    }

    fn set_rename_options(&mut self, options: vlie_core::config_defaults::RenameOptions) {
        VlieDatabase::set_rename_options(self, options);
    }

    fn extract_local_options(&self) -> vlie_core::config_defaults::ExtractLocalOptions {
        VlieDatabase::extract_local_options(self)
    }

    fn set_extract_local_options(
        &mut self,
        options: vlie_core::config_defaults::ExtractLocalOptions,
    ) {
        VlieDatabase::set_extract_local_options(self, options);
    }

    fn language_versions(&self) -> Option<LanguageVersions> {
        VlieDatabase::language_versions(self)
    }

    fn set_language_versions(&mut self, versions: LanguageVersions) {
        VlieDatabase::set_language_versions(self, versions);
    }

    fn classpath(&self) -> Option<ClasspathInput> {
        VlieDatabase::classpath(self)
    }

    fn set_classpath(&mut self, cp: ClasspathInput) {
        VlieDatabase::set_classpath(self, cp);
    }

    fn module_assignments(&self) -> Option<ModuleAssignments> {
        VlieDatabase::module_assignments(self)
    }

    fn set_module_assignments(&mut self, assignments: ModuleAssignments) {
        VlieDatabase::set_module_assignments(self, assignments);
    }

    fn file_compilations(&self) -> Option<FileCompilations> {
        VlieDatabase::file_compilations(self)
    }

    fn set_file_compilations(&mut self, compilations: FileCompilations) {
        VlieDatabase::set_file_compilations(self, compilations);
    }

    fn completion_stats(&self) -> Option<CompletionStats> {
        VlieDatabase::completion_stats(self)
    }

    fn set_completion_stats(&mut self, stats: CompletionStats) {
        VlieDatabase::set_completion_stats(self, stats);
    }

    fn classpath_completeness(&self) -> Option<ClasspathCompleteness> {
        VlieDatabase::classpath_completeness(self)
    }

    fn set_classpath_completeness(&mut self, completeness: ClasspathCompleteness) {
        VlieDatabase::set_classpath_completeness(self, completeness);
    }

    fn default_build(&self) -> Option<DefaultBuild> {
        VlieDatabase::default_build(self)
    }

    fn set_default_build(&mut self, default_build: DefaultBuild) {
        VlieDatabase::set_default_build(self, default_build);
    }

    fn module_placements(&self) -> Option<ModulePlacements> {
        VlieDatabase::module_placements(self)
    }

    fn set_module_placements(&mut self, placements: ModulePlacements) {
        VlieDatabase::set_module_placements(self, placements);
    }

    fn source_paths(&self) -> Option<SourcePaths> {
        VlieDatabase::source_paths(self)
    }

    fn set_source_paths(&mut self, paths: SourcePaths) {
        VlieDatabase::set_source_paths(self, paths);
    }

    fn compiler_options(&self) -> Option<CompilerOptions> {
        VlieDatabase::compiler_options(self)
    }

    fn set_compiler_options(&mut self, options: CompilerOptions) {
        VlieDatabase::set_compiler_options(self, options);
    }

    fn external_diagnostics(&self) -> Option<crate::ExternalDiagnostics> {
        VlieDatabase::external_diagnostics(self)
    }

    fn set_external_diagnostics(&mut self, diagnostics: crate::ExternalDiagnostics) {
        VlieDatabase::set_external_diagnostics(self, diagnostics);
    }

    fn diagnostics_configs(&self) -> &[(SmolStr, DiagnosticsConfig)] {
        VlieDatabase::diagnostics_configs(self)
    }

    fn set_diagnostics_config(&mut self, config: DiagnosticsConfig) {
        VlieDatabase::set_diagnostics_config(self, config);
    }

    fn active_extensions(&self) -> &crate::ActiveExtensions {
        VlieDatabase::active_extensions(self)
    }

    fn extension_host(&self) -> &dyn crate::ExtensionHost {
        self.extension_host.as_ref()
    }

    fn class_archive_reader_id(&self) -> crate::ClassArchiveReaderId {
        VlieDatabase::class_archive_reader_id(self)
    }

    fn class_archive_reader(&self) -> Option<&dyn crate::ClassArchiveReader> {
        let _ = VlieDatabase::class_archive_reader_id(self);
        self.class_archive_reader.as_deref()
    }

    fn extension_config_files(&self) -> Option<crate::ExtensionConfigFiles> {
        VlieDatabase::extension_config_files(self)
    }

    fn set_extension_config_files(&mut self, files: crate::ExtensionConfigFiles) {
        VlieDatabase::set_extension_config_files(self, files);
    }

    fn set_library_cache_lease(&mut self, lease: Option<Arc<dyn std::any::Any + Send + Sync>>) {
        self.library_cache_lease = lease;
    }
}

impl Clone for VlieDatabase {
    fn clone(&self) -> Self {
        let mut db = Self {
            storage: self.storage.clone(),
            call: None,
            files: Arc::clone(&self.files),
            availability: Arc::clone(&self.availability),
            full_parse_observations: Arc::clone(&self.full_parse_observations),
            handles: self.handles,
            extension_host: Arc::clone(&self.extension_host),
            stale_load_revision: Arc::clone(&self.stale_load_revision),
            library_cache_lease: self.library_cache_lease.clone(),
            class_archive_reader: self.class_archive_reader.clone(),
        };
        db.set_call(self.call.clone());
        db
    }
}

// The concurrency contract for the database, asserted at its definition.
//
// `VlieDatabase` is `Send + Clone` and deliberately **not** `Sync`. That is
// Salsa's parallel model, not an oversight: `salsa::Storage` embeds a
// `ZalsaLocal` holding the *current thread's* query stack (a
// `RefCell<QueryStack>`) and its page cache, while the shared query graph lives
// behind an `Arc<Zalsa>` inside it. So a database handle is a per-thread view
// onto shared state, and the way to analyze on N threads is N cloned handles —
// `db.clone()` per worker — never one `&VlieDatabase` shared across them.
//
// Anything that tries to hold `&VlieDatabase` across a thread boundary, or to
// bound a parallel driver on `D: Db + Sync`, is therefore a design error rather
// than a missing impl, and no amount of work on this struct will make it
// compile. The `Sync` assertions below apply only to the input handles, which
// are plain interned ids and genuinely are shareable.
//
// The rest of the struct is chosen to preserve `Send + Clone`: `Arc<DashMap>`
// and `Arc<AtomicU8>` rather than `Rc<RefCell<_>>`, and `Copy` input handles.
// Without these assertions, an `Rc` introduced here would compile and surface
// as an unexplained error in the analysis driver.
//
// See `project/specs/SPC-0110-salsa-query-database.md`.
const _: fn() = || {
    fn assert_send_sync<T: Send + Sync>() {}
    // The bound every parallel consumer of the database must use.
    fn assert_parallel_handle<T: Send + Clone>() {}

    assert_parallel_handle::<VlieDatabase>();
    // Input handles are interned ids and do cross threads freely. Every
    // `#[salsa::input]` of this crate is listed, which
    // `tests/it/input_handle_guard.rs` checks.
    assert_send_sync::<crate::ClasspathCompleteness>();
    assert_send_sync::<crate::ClasspathInput>();
    assert_send_sync::<crate::CompilerOptions>();
    assert_send_sync::<crate::CompletionStats>();
    assert_send_sync::<crate::DefaultBuild>();
    assert_send_sync::<crate::DiagnosticsConfig>();
    assert_send_sync::<crate::ExtensionConfigFiles>();
    assert_send_sync::<crate::ExternalDiagnostics>();
    assert_send_sync::<crate::FileCompilations>();
    assert_send_sync::<Handles>();
    assert_send_sync::<crate::LanguageVersions>();
    assert_send_sync::<crate::ModuleAssignments>();
    assert_send_sync::<crate::ModulePlacements>();
    assert_send_sync::<crate::SourceFile>();
    assert_send_sync::<crate::SourcePaths>();
    assert_send_sync::<crate::Workspace>();
    // The values an input field holds cross with them.
    assert_send_sync::<crate::ClassArchiveReaderId>();
    assert_send_sync::<crate::LazyText>();
    assert_send_sync::<crate::ReparseBase>();
    assert_send_sync::<crate::SourceText>();
    assert_send_sync::<crate::TokenCacheSnapshot>();
    assert_send_sync::<vlie_core::FileId>();
};
