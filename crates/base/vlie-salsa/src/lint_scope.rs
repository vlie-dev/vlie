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
    /// See [`SeverityOverrides::decide_in`] for the precedence rules.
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
    let configured = workspace
        .files(db)
        .iter()
        .filter_map(|&file| Some((file, diagnostics_config_for_file(db, file)?)));
    for (file, bucket) in configured {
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
