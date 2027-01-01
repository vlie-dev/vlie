// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The diagnostic configuration as it applies to one file or to the files of
//! a compilation, with the settings `.vlie.toml` gives them by path.
//!
//! `[lint].exclude` and `[[lint.overrides]]` globs are matched once per file,
//! inside the tracked query behind [`crate::diagnostics_config_for_file`]. Its
//! result is the file's bucket: the settings of the entries that match it.
//! Two files with equal settings are in one bucket, so an edit to an entry
//! re-executes only the checks of the files whose bucket it changes.

use std::collections::BTreeMap;

use smol_str::SmolStr;
use vlie_diagnostics::{
    DiagnosticKind, PathSettings, Severity, SeverityDecision, SeverityOverrides, SourceOrigin,
};

use crate::{
    CompilationId, Db, DiagnosticsConfig, FileId, OptionsOwner, diagnostics_config_for_file,
};

/// A [`DiagnosticsConfig`] as it applies to one file: the project settings,
/// and what the configuration's path globs say about the file.
#[derive(Clone, PartialEq, Eq)]
pub struct FileDiagnosticsConfig {
    config: DiagnosticsConfig,
    path: PathSettings,
}

impl DiagnosticsConfig {
    /// The configuration for what no path glob selects.
    pub fn project_wide(self) -> FileDiagnosticsConfig {
        FileDiagnosticsConfig {
            config: self,
            path: PathSettings::Unmatched,
        }
    }

    /// The configuration for the file at the logical path `path`. It matches
    /// every glob, so a query reads [`diagnostics_config_for_file`] instead.
    pub(crate) fn at_path(self, db: &dyn Db, path: &str) -> FileDiagnosticsConfig {
        FileDiagnosticsConfig {
            config: self,
            path: self.path_lints(db).settings_for(path),
        }
    }

    /// The configuration for `file`, whether or not it is the one the
    /// database has installed for it.
    pub fn for_file(self, db: &dyn Db, file: FileId) -> FileDiagnosticsConfig {
        if let Some(installed) = diagnostics_config_for_file(db, file)
            && installed.config == self
        {
            return installed;
        }
        db.lookup_file(file).map_or_else(
            || self.project_wide(),
            |source| self.at_path(db, source.path(db)),
        )
    }

    /// Resolves the severity of `kind` in a written file that no path glob
    /// selects, where its level before any override is `base`
    /// ([`crate::diagnostic_level`]).
    pub fn resolve_severity(
        self,
        db: &dyn Db,
        kind: DiagnosticKind,
        base: Severity,
    ) -> Option<Severity> {
        self.project_wide()
            .resolve(db, kind, base, SourceOrigin::Written)
    }
}

impl FileDiagnosticsConfig {
    /// The configuration every file of the folder shares.
    pub fn config(&self) -> DiagnosticsConfig {
        self.config
    }

    fn overrides<'a>(&'a self, db: &'a dyn Db, origin: SourceOrigin) -> SeverityOverrides<'a> {
        let config = self.config;
        SeverityOverrides {
            path: &self.path,
            disabled_rules: config.disabled_rules(db),
            disabled_categories: config.disabled_categories(db),
            severity_overrides: config.severity_overrides(db),
            category_overrides: config.category_overrides(db),
            group_overrides: config.group_overrides(db),
            lint_enabled: config.lint_enabled(db),
            lint_default_severity: config.lint_default_severity(db),
            // Read only where it decides, so a written file's queries don't
            // depend on the setting.
            lint_generated: origin == SourceOrigin::Generated && config.lint_generated(db),
        }
    }

    /// Resolves the effective severity of `kind` in a file of `origin` where
    /// its level before any override is `base` ([`crate::diagnostic_level`]).
    /// See [`SeverityOverrides::resolve_in`] for the precedence rules.
    pub fn resolve(
        &self,
        db: &dyn Db,
        kind: DiagnosticKind,
        base: Severity,
        origin: SourceOrigin,
    ) -> Option<Severity> {
        self.decide(db, kind, base, origin).level
    }

    /// [`resolve`](Self::resolve) with the tier that decided the level.
    pub fn decide(
        &self,
        db: &dyn Db,
        kind: DiagnosticKind,
        base: Severity,
        origin: SourceOrigin,
    ) -> SeverityDecision {
        self.overrides(db, origin).decide_in(kind, base, origin)
    }

    /// [`resolve`](Self::resolve), where a severity below the run's
    /// `min_severity` is off.
    pub fn reported(
        &self,
        db: &dyn Db,
        kind: DiagnosticKind,
        base: Severity,
        origin: SourceOrigin,
    ) -> Option<Severity> {
        let severity = self.resolve(db, kind, base, origin)?;
        self.config
            .min_severity(db)
            .is_none_or(|floor| severity <= floor)
            .then_some(severity)
    }

    /// The level the check that reports `kind` runs at, in a file where
    /// `kind`'s level before any override is `base`: the one it is
    /// [reported](Self::reported) at, or `None` where neither the
    /// configuration [turns it on](SeverityOverrides::turns_on) nor `lint_on`
    /// says the compilation's compiler enables it.
    pub fn check_level(
        &self,
        db: &dyn Db,
        kind: DiagnosticKind,
        base: Severity,
        origin: SourceOrigin,
        lint_on: impl FnOnce() -> bool,
    ) -> Option<Severity> {
        self.reported(db, kind, base, origin)
            .filter(|_| self.overrides(db, origin).turns_on(kind) || lint_on())
    }

    /// Whether the check that reports `kind` runs, as
    /// [`check_level`](Self::check_level) decides it.
    pub fn runs(
        &self,
        db: &dyn Db,
        kind: DiagnosticKind,
        base: Severity,
        origin: impl FnOnce() -> SourceOrigin,
        lint_on: impl FnOnce() -> bool,
    ) -> bool {
        self.check_level(db, kind, base, origin(), lint_on)
            .is_some()
    }
}

/// The files a check of a whole compilation speaks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckedFiles<'a> {
    /// Every file of the workspace.
    Workspace,
    /// The files of a build module.
    Module(&'a SmolStr),
    /// The files that compile with the default options
    /// ([`OptionsOwner::Default`]).
    Default,
    /// The files of these compilations.
    Compilations(&'a [CompilationId]),
    /// These files.
    Files(&'a [FileId]),
}

impl CheckedFiles<'_> {
    /// The build module that owns the files, where one does.
    fn module(&self) -> Option<&SmolStr> {
        match self {
            Self::Module(module) => Some(module),
            Self::Compilations(compilations) => compilations.first().map(|id| &id.module),
            Self::Workspace | Self::Default | Self::Files(_) => None,
        }
    }
}

/// The distinct buckets the workspace's files are in, by what compiles them.
/// A bucket is a folder's configuration with the settings its path globs
/// give, so the files of one compilation can be in the buckets of several
/// folders.
#[derive(Clone, Default, PartialEq, Eq)]
struct CheckedBuckets {
    workspace: Vec<FileDiagnosticsConfig>,
    default: Vec<FileDiagnosticsConfig>,
    by_module: BTreeMap<SmolStr, Vec<FileDiagnosticsConfig>>,
    by_compilation: BTreeMap<CompilationId, Vec<FileDiagnosticsConfig>>,
}

fn add_bucket(to: &mut Vec<FileDiagnosticsConfig>, bucket: &FileDiagnosticsConfig) {
    if !to.contains(bucket) {
        to.push(bucket.clone());
    }
}

/// The buckets of the workspace's files. An edit that leaves every set of
/// buckets as it was re-executes no check of a compilation.
#[salsa::tracked(returns(ref))]
fn checked_buckets(db: &dyn Db) -> CheckedBuckets {
    let mut buckets = CheckedBuckets::default();
    let Some(workspace) = db.workspace() else {
        return buckets;
    };
    let assignments = db.module_assignments().map(|a| a.by_file(db));
    let compilations = db.file_compilations().map(|c| c.by_file(db));
    let options = db.compiler_options();
    for &file in workspace.files(db).iter() {
        let Some(bucket) = diagnostics_config_for_file(db, file) else {
            continue;
        };
        add_bucket(&mut buckets.workspace, &bucket);
        if let Some(module) = assignments.and_then(|by_file| by_file.get(&file)) {
            add_bucket(
                buckets.by_module.entry(module.clone()).or_default(),
                &bucket,
            );
        }
        if let Some(compilation) = compilations.and_then(|by_file| by_file.get(&file)) {
            add_bucket(
                buckets
                    .by_compilation
                    .entry(compilation.clone())
                    .or_default(),
                &bucket,
            );
        }
        if options.is_none_or(|options| options.owner_of(db, file) == OptionsOwner::Default) {
            add_bucket(&mut buckets.default, &bucket);
        }
    }
    buckets
}

/// The configuration for each bucket a file of `files` is in, in every
/// workspace folder that holds one, or `None` where the database has no
/// configuration. A module or compilation with no file has the project
/// settings of its descriptor's folder, and any other scope with none those
/// of the first folder.
fn buckets_of(db: &dyn Db, files: CheckedFiles<'_>) -> Option<Vec<FileDiagnosticsConfig>> {
    let configs = db.diagnostics_configs();
    let (_, first) = configs.first()?;
    if configs.len() == 1 && first.path_lints(db).is_empty() {
        return Some(vec![first.project_wide()]);
    }
    let mut found = Vec::new();
    match files {
        CheckedFiles::Workspace => found.clone_from(&checked_buckets(db).workspace),
        CheckedFiles::Default => found.clone_from(&checked_buckets(db).default),
        CheckedFiles::Module(module) => {
            if let Some(buckets) = checked_buckets(db).by_module.get(module) {
                found.clone_from(buckets);
            }
        }
        CheckedFiles::Compilations(compilations) => {
            let buckets = &checked_buckets(db).by_compilation;
            for bucket in compilations
                .iter()
                .filter_map(|id| buckets.get(id))
                .flatten()
            {
                add_bucket(&mut found, bucket);
            }
        }
        CheckedFiles::Files(files) => {
            for bucket in files
                .iter()
                .filter_map(|&file| diagnostics_config_for_file(db, file))
            {
                add_bucket(&mut found, &bucket);
            }
        }
    }
    if found.is_empty() {
        let config = files
            .module()
            .and_then(|module| db.compiler_options()?.descriptors(db).get(module))
            .and_then(|path| crate::diagnostics_config_for_path(db, path))
            .unwrap_or(*first);
        found.push(config.project_wide());
    }
    Some(found)
}

/// The level the check of a whole compilation that reports `kind`, whose
/// level before any configuration is `base`, runs at: the most severe of the
/// levels it runs at in the buckets the files of `files` are in, or `None`
/// where it runs in none of them. A bucket where the check is off adds no
/// level, so what a finding is reported at is what turned it on.
pub(crate) fn level_in(
    db: &dyn Db,
    files: CheckedFiles<'_>,
    kind: DiagnosticKind,
    base: Severity,
    lint_on: impl Fn() -> bool,
) -> Option<Severity> {
    let lint_on = || !kind.configurable_at(base) || lint_on();
    match buckets_of(db, files) {
        Some(buckets) => buckets
            .iter()
            .filter_map(|bucket| bucket.check_level(db, kind, base, SourceOrigin::Written, lint_on))
            .min(),
        None => lint_on().then_some(base),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::Arc;

    use parking_lot::Mutex;
    use salsa::Setter as _;
    use vlie_core::Language;
    use vlie_diagnostics::{LevelTable, PathGlobs, PathLints, PathOverride};

    use super::*;
    use crate::{
        CompilerOptions, FileCompilations, JavacOptions, ModuleAssignments, SourceFile, TestDb,
        check_enabled, compilation_level_by,
    };

    const KIND: DiagnosticKind = DiagnosticKind::UnusedImport;

    #[salsa::tracked(returns(copy))]
    fn probe_check(db: &dyn Db, source: SourceFile) -> bool {
        check_enabled(db, source.file_id(db), KIND)
    }

    #[salsa::tracked(returns(copy))]
    fn probe_workspace_check(db: &dyn Db) -> bool {
        compilation_level_by(db, CheckedFiles::Workspace, KIND, || true).is_some()
    }

    fn globs(patterns: &[&str]) -> PathGlobs {
        PathGlobs::compile(patterns.iter().map(|&p| p.to_owned()).collect()).unwrap()
    }

    /// Settings below `/w`: `exclude`, and an entry giving [`KIND`] a rule
    /// setting for each of `entries`.
    fn lints(exclude: &[&str], entries: &[(&str, Option<Severity>)]) -> PathLints {
        let overrides = entries
            .iter()
            .map(|&(glob, setting)| PathOverride {
                files: globs(&[glob]),
                levels: Arc::new(LevelTable {
                    rules: BTreeMap::from([(KIND.code().to_owned(), setting)]),
                    ..LevelTable::default()
                }),
            })
            .collect();
        PathLints::new("/w".into(), SmolStr::default(), globs(exclude), overrides)
    }

    fn install(db: &mut TestDb, path_lints: PathLints) -> DiagnosticsConfig {
        let config = DiagnosticsConfig::builder(
            BTreeSet::new(),
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            true,
            None,
            None,
        )
        .path_lints(path_lints)
        .new(db.db());
        db.db_mut().set_diagnostics_config(config);
        config
    }

    /// REQ-6227: an edit to the path settings re-executes the checks of the
    /// files whose bucket it changes, and of no other file.
    #[test]
    fn an_override_edit_reruns_only_the_files_whose_bucket_changed() {
        let logs = Arc::new(Mutex::new(Some(Vec::new())));
        let mut db = TestDb::with_logs(Arc::clone(&logs));
        let files = ["/w/a/A.java", "/w/b/B.java", "/w/c/C.java"]
            .map(|path| db.add_file_at(path, "class A {}", Language::Java).0);
        db.seal_workspace();
        let hint = Some(Severity::Hint);
        let config = install(&mut db, lints(&[], &[("a/**", None), ("b/**", hint)]));
        // The answers, and how many files' checks ran to give them.
        let probe = |db: &TestDb| {
            *logs.lock() = Some(Vec::new());
            let on = files.map(|file| probe_check(db.db(), file));
            let ran = logs.lock().take().unwrap();
            let count = ran.iter().filter(|e| e.contains("probe_check")).count();
            (on, count)
        };
        assert_eq!(probe(&db), ([false, true, true], 3));

        for (edit, expected) in [
            // One entry's setting changes: only its file.
            (
                lints(&[], &[("a/**", hint), ("b/**", hint)]),
                ([true, true, true], 1),
            ),
            // A new first entry shifts the others but selects no file.
            (
                lints(&[], &[("z/**", None), ("a/**", hint), ("b/**", hint)]),
                ([true, true, true], 0),
            ),
            // Another glob selects the same file.
            (
                lints(&[], &[("**/A.java", hint), ("b/**", hint)]),
                ([true, true, true], 0),
            ),
            // An exclusion joins: only the excluded file.
            (
                lints(&["c/**"], &[("a/**", hint), ("b/**", hint)]),
                ([true, true, false], 1),
            ),
        ] {
            config.set_path_lints(db.db_mut()).to(edit);
            assert_eq!(probe(&db), expected);
        }
    }

    /// A check of a compilation runs where any of its files has it on, and is
    /// reported at the most severe level they give it.
    #[test]
    fn a_compilation_check_follows_the_buckets_of_its_files() {
        let mut db = TestDb::new();
        let ids = [
            "/w/app/main/A.java",
            "/w/app/test/B.java",
            "/w/gen/C.java",
            "/w/free/D.java",
        ]
        .map(|path| db.add_file_at(path, "class A {}", Language::Java).1);
        db.seal_workspace();
        let compilation = |name: &str| CompilationId {
            module: "app".into(),
            name: name.into(),
        };
        let (main, test) = (compilation("main"), compilation("test"));
        let assignments = ModuleAssignments::new(
            db.db(),
            BTreeMap::from([
                (ids[0], "app".into()),
                (ids[1], "app".into()),
                (ids[2], "gen".into()),
            ]),
            BTreeMap::new(),
        );
        db.db_mut().set_module_assignments(assignments);
        let compilations = FileCompilations::new(
            db.db(),
            BTreeMap::from([(ids[0], main.clone()), (ids[1], test.clone())]),
            BTreeMap::new(),
        );
        db.db_mut().set_file_compilations(compilations);
        let options = CompilerOptions::new(
            db.db(),
            BTreeMap::from([
                ("app".into(), Arc::default()),
                ("gen".into(), Arc::default()),
            ]),
            BTreeMap::new(),
            Arc::default(),
            BTreeMap::new(),
            Arc::from([]),
        );
        db.db_mut().set_compiler_options(options);
        let config = install(
            &mut db,
            lints(
                &["gen/**"],
                &[("app/**", Some(Severity::Error)), ("**/test/**", None)],
            ),
        );
        let base = KIND.default_severity();
        let error = Some(Severity::Error);
        let (app, gen_, gone) = ("app".into(), "gen".into(), "gone".into());
        let both = [test, main];
        for (files, level) in [
            (CheckedFiles::Compilations(&both[..1]), None),
            (CheckedFiles::Compilations(&both[1..]), error),
            (CheckedFiles::Compilations(&both), error),
            (CheckedFiles::Module(&app), error),
            (CheckedFiles::Module(&gen_), None),
            (CheckedFiles::Files(&[ids[1], ids[2]]), None),
            (CheckedFiles::Files(&[ids[0], ids[2]]), error),
            // A module with no file, and the files no module compiles, have
            // the project settings.
            (CheckedFiles::Module(&gone), Some(base)),
            (CheckedFiles::Default, Some(base)),
            (CheckedFiles::Workspace, error),
        ] {
            assert_eq!(
                compilation_level_by(db.db(), files, KIND, || true),
                level,
                "{files:?}"
            );
        }
        assert!(probe_workspace_check(db.db()));
        config
            .set_path_lints(db.db_mut())
            .to(lints(&["**"], &[("app/**", Some(Severity::Error))]));
        assert!(!probe_workspace_check(db.db()));
        // A compiler error has no configuration to turn it off.
        let hard = DiagnosticKind::TypeMismatch;
        assert_eq!(
            compilation_level_by(db.db(), CheckedFiles::Workspace, hard, || false),
            Some(hard.default_severity())
        );
    }

    /// A file whose settings leave a code to a lint category that is off
    /// doesn't run its check, so it says nothing about the level of what the
    /// other files' settings turn on.
    #[test]
    fn a_file_the_check_is_off_in_gives_a_finding_no_level() {
        let kind = DiagnosticKind::UnusedLocalVariable;
        assert!(!kind.enabled_by_default());
        assert!(kind.default_severity() < Severity::Hint);
        let mut db = TestDb::new();
        for path in ["/w/a/A.java", "/w/b/B.java"] {
            db.add_file_at(path, "class A {}", Language::Java);
        }
        db.seal_workspace();
        let levels = LevelTable {
            rules: BTreeMap::from([(kind.code().to_owned(), Some(Severity::Hint))]),
            ..LevelTable::default()
        };
        let entry = PathOverride {
            files: globs(&["a/**"]),
            levels: Arc::new(levels),
        };
        install(
            &mut db,
            PathLints::new(
                "/w".into(),
                SmolStr::default(),
                PathGlobs::default(),
                vec![entry].into(),
            ),
        );
        let level =
            |lint_on| compilation_level_by(db.db(), CheckedFiles::Workspace, kind, || lint_on);
        assert_eq!(level(false), Some(Severity::Hint));
        assert_eq!(level(true), Some(kind.default_severity()));
    }

    /// The files that compile with the default options are the ones neither a
    /// compilation nor a module states options for, so a compilation with
    /// options of its own says nothing about them.
    #[test]
    fn the_default_options_scope_leaves_out_a_compilation_with_its_own() {
        let mut db = TestDb::new();
        let [plain, own] = ["/w/plain/A.java", "/w/own/B.java"]
            .map(|path| db.add_file_at(path, "class A {}", Language::Java).1);
        db.seal_workspace();
        let id = CompilationId {
            module: "app".into(),
            name: "main".into(),
        };
        let assignments = ModuleAssignments::new(
            db.db(),
            BTreeMap::from([(plain, "plain".into()), (own, "app".into())]),
            BTreeMap::new(),
        );
        db.db_mut().set_module_assignments(assignments);
        let compilations = FileCompilations::new(
            db.db(),
            BTreeMap::from([(own, id.clone())]),
            BTreeMap::new(),
        );
        db.db_mut().set_file_compilations(compilations);
        let options = CompilerOptions::new(
            db.db(),
            BTreeMap::new(),
            BTreeMap::from([(id.clone(), Arc::<JavacOptions>::default())]),
            Arc::default(),
            BTreeMap::new(),
            Arc::from([]),
        );
        db.db_mut().set_compiler_options(options);
        assert_eq!(options.owner_of(db.db(), plain), OptionsOwner::Default);
        assert_eq!(
            options.owner_of(db.db(), own),
            OptionsOwner::Compilation(id.clone())
        );
        install(&mut db, lints(&["plain/**"], &[]));
        let level = |files| compilation_level_by(db.db(), files, KIND, || true);
        assert_eq!(level(CheckedFiles::Default), None);
        assert_eq!(
            level(CheckedFiles::Compilations(&[id])),
            Some(KIND.default_severity())
        );
    }

    /// A scope takes the settings of every workspace folder that holds one of
    /// its files, whichever folder comes first and whichever holds the
    /// module's descriptor, and only a scope with no file falls back to the
    /// descriptor's folder.
    #[test]
    fn a_scope_reads_the_configuration_of_every_folder_it_has_files_in() {
        let mut db = TestDb::new();
        let ids = ["/w/A.java", "/x/B.java"]
            .map(|path| db.add_file_at(path, "class A {}", Language::Java).1);
        db.seal_workspace();
        let assignments = ModuleAssignments::new(
            db.db(),
            ids.map(|id| (id, SmolStr::new("app"))).into(),
            BTreeMap::new(),
        );
        db.db_mut().set_module_assignments(assignments);
        let options = CompilerOptions::new(
            db.db(),
            BTreeMap::new(),
            BTreeMap::new(),
            Arc::default(),
            BTreeMap::from([
                ("app".into(), "/w/pom.xml".into()),
                ("empty-w".into(), "/w/empty/pom.xml".into()),
                ("empty-x".into(), "/x/empty/pom.xml".into()),
            ]),
            Arc::from([]),
        );
        db.db_mut().set_compiler_options(options);
        let config = |exclude: &[&str], level, floor| {
            DiagnosticsConfig::builder(
                BTreeSet::new(),
                BTreeSet::new(),
                BTreeMap::from([(KIND.code().to_owned(), level)]),
                BTreeMap::new(),
                true,
                None,
                floor,
            )
            .path_lints(PathLints::new(
                "/w".into(),
                SmolStr::default(),
                globs(exclude),
                Box::default(),
            ))
            .new(db.db())
        };
        // `/w` excludes its file, and `/x` reports the code as a warning.
        let off = config(&["**"], Severity::Error, None);
        let on = config(&[], Severity::Warning, None);
        let floored = config(&[], Severity::Warning, Some(Severity::Error));
        let app = "app".into();
        let shared = [
            CheckedFiles::Workspace,
            CheckedFiles::Default,
            CheckedFiles::Module(&app),
            CheckedFiles::Files(&ids),
        ];
        for (x, level) in [(on, Some(Severity::Warning)), (floored, None)] {
            for folders in [[("/w", off), ("/x", x)], [("/x", x), ("/w", off)]] {
                db.db_mut()
                    .set_diagnostics_configs(folders.map(|(root, c)| (root.into(), c)).into());
                for files in shared {
                    assert_eq!(
                        compilation_level_by(db.db(), files, KIND, || true),
                        level,
                        "{files:?}"
                    );
                }
            }
        }
        // With no file, the descriptor's folder decides, by its project
        // settings alone.
        let empty = |name: &str| {
            compilation_level_by(db.db(), CheckedFiles::Module(&name.into()), KIND, || true)
        };
        assert_eq!(empty("empty-w"), Some(Severity::Error));
        assert_eq!(empty("empty-x"), None);
    }

    /// An entry turns on a code that is off by default with a rule or group
    /// level, and a theme's level doesn't.
    #[test]
    fn an_override_turns_on_a_default_off_code_like_the_project_tables() {
        let kind = DiagnosticKind::UnusedLocalVariable;
        assert!(!kind.enabled_by_default());
        let warning = Some(Severity::Warning);
        let group = vlie_diagnostics::DiagnosticGroup::parse("java/unused").unwrap();
        for (levels, on) in [
            (
                LevelTable {
                    rules: BTreeMap::from([(kind.code().to_owned(), warning)]),
                    ..LevelTable::default()
                },
                true,
            ),
            (
                LevelTable {
                    groups: BTreeMap::from([(group, warning)]),
                    ..LevelTable::default()
                },
                true,
            ),
            (
                LevelTable {
                    categories: BTreeMap::from([(kind.category(), warning)]),
                    ..LevelTable::default()
                },
                false,
            ),
        ] {
            let mut db = TestDb::new();
            let (_, inside) = db.add_file_at("/w/a/A.java", "class A {}", Language::Java);
            let (_, outside) = db.add_file_at("/w/b/B.java", "class B {}", Language::Java);
            db.seal_workspace();
            let entry = PathOverride {
                files: globs(&["a/**"]),
                levels: Arc::new(levels),
            };
            install(
                &mut db,
                PathLints::new(
                    "/w".into(),
                    SmolStr::default(),
                    PathGlobs::default(),
                    Box::new([entry]),
                ),
            );
            assert_eq!(check_enabled(db.db(), inside, kind), on);
            assert!(!check_enabled(db.db(), outside, kind));
        }
    }
}
