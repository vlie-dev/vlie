// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `.vlie.toml` lint settings that apply to some files by path:
//! `[lint].exclude` and `[[lint.overrides]]` (`SPC-0770`).

use std::collections::BTreeMap;
use std::sync::Arc;

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use smol_str::{SmolStr, format_smolstr};

use crate::diagnostics::{Category, DiagnosticGroup, DiagnosticKind, Severity, SeverityOverrides};
use vlie_core::below_logical_root;

/// What a configuration entry says about the diagnostics it names: a level,
/// or `None` for `"off"`.
pub(crate) type Setting = Option<Severity>;

/// A glob pattern that can't select a file.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("invalid glob {glob:?}: {reason}")]
pub struct InvalidGlob {
    /// The pattern as it was written.
    pub glob: String,
    /// Why it is rejected.
    pub reason: String,
}

/// Compiled path globs, equal when their patterns are.
///
/// A path matches when any pattern does. `*` and `?` stay in one directory,
/// `**` crosses directories, and matching is case-sensitive on every platform.
#[derive(Clone, Debug, Default)]
pub struct PathGlobs {
    patterns: Box<[String]>,
    set: GlobSet,
}

impl PartialEq for PathGlobs {
    fn eq(&self, other: &Self) -> bool {
        self.patterns == other.patterns
    }
}

impl Eq for PathGlobs {}

impl PathGlobs {
    /// Compiles `patterns`, each relative to a folder the caller knows.
    ///
    /// # Errors
    ///
    /// Fails on malformed glob syntax, and on a pattern no relative path can
    /// match: an empty one, one that starts with `/`, and one with a `.` or
    /// `..` component.
    pub fn compile(patterns: Vec<String>) -> Result<Self, InvalidGlob> {
        let mut set = GlobSetBuilder::new();
        for pattern in &patterns {
            let invalid = |reason: String| InvalidGlob {
                glob: pattern.clone(),
                reason,
            };
            if pattern.is_empty() {
                return Err(invalid("the pattern is empty".to_owned()));
            }
            if pattern.starts_with('/') {
                return Err(invalid(
                    "the pattern must be relative to the configuration file's folder".to_owned(),
                ));
            }
            if pattern.split('/').any(|part| matches!(part, "." | "..")) {
                return Err(invalid(
                    "the pattern must not contain a \".\" or \"..\" component".to_owned(),
                ));
            }
            let glob = GlobBuilder::new(pattern)
                .literal_separator(true)
                .backslash_escape(true)
                .build()
                .map_err(|error| invalid(error.kind().to_string()))?;
            set.add(glob);
        }
        let set = set.build().map_err(|error| InvalidGlob {
            glob: error.glob().unwrap_or_default().to_owned(),
            reason: error.kind().to_string(),
        })?;
        Ok(Self {
            patterns: patterns.into(),
            set,
        })
    }

    /// Whether there is no pattern, so no path matches.
    pub fn is_empty(&self) -> bool {
        self.patterns.is_empty()
    }

    /// Whether a pattern matches `path`, a `/`-separated relative path.
    pub fn is_match(&self, path: &str) -> bool {
        self.set.is_match(path)
    }
}

/// The settings one `[[lint.overrides]]` entry gives rules, themes and
/// groups, where `None` means `"off"`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct LevelTable {
    /// Settings by diagnostic code.
    pub rules: BTreeMap<String, Option<Severity>>,
    /// Settings by theme.
    pub categories: BTreeMap<Category, Option<Severity>>,
    /// Settings by diagnostic group.
    pub groups: BTreeMap<DiagnosticGroup, Option<Severity>>,
}

impl LevelTable {
    /// Whether a setting raises what it names to [`Severity::Error`].
    pub fn sets_error(&self) -> bool {
        self.rules
            .values()
            .chain(self.categories.values())
            .chain(self.groups.values())
            .any(|&setting| setting == Some(Severity::Error))
    }
}

/// One `[[lint.overrides]]` entry: the files it selects and their settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathOverride {
    /// The files the entry applies to.
    pub files: PathGlobs,
    /// What it sets for them.
    pub levels: Arc<LevelTable>,
}

/// The path-scoped lint settings of one `.vlie.toml`, with the folder their
/// globs are relative to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PathLints {
    root: SmolStr,
    prefix: SmolStr,
    exclude: PathGlobs,
    overrides: Box<[PathOverride]>,
}

impl PathLints {
    /// Settings whose globs match the part of a file's logical path below
    /// `root`, after `prefix`: the `/`-separated path from the configuration
    /// file's folder to `root`, empty where they are the same folder.
    ///
    /// Settings that name no file are equal whatever their folder is.
    pub fn new(
        root: SmolStr,
        prefix: SmolStr,
        exclude: PathGlobs,
        overrides: Box<[PathOverride]>,
    ) -> Self {
        if exclude.is_empty() && overrides.is_empty() {
            return Self::default();
        }
        Self {
            root,
            prefix,
            exclude,
            overrides,
        }
    }

    /// The `[[lint.overrides]]` entries, in file order.
    pub fn overrides(&self) -> &[PathOverride] {
        &self.overrides
    }

    /// Whether no glob is configured, so no file has settings by path.
    pub fn is_empty(&self) -> bool {
        self.exclude.is_empty() && self.overrides.is_empty()
    }

    /// The settings that apply to the file at the logical path `path`.
    pub fn settings_for(&self, path: &str) -> PathSettings {
        if self.is_empty() {
            return PathSettings::Unmatched;
        }
        let Some(below) = below_logical_root(path, &self.root) else {
            return PathSettings::Unmatched;
        };
        let prefixed;
        let path = if self.prefix.is_empty() {
            below
        } else {
            prefixed = format_smolstr!("{}/{below}", self.prefix);
            prefixed.as_str()
        };
        if self.exclude.is_match(path) {
            return PathSettings::Excluded;
        }
        let matching: Arc<[Arc<LevelTable>]> = self
            .overrides
            .iter()
            .filter(|entry| entry.files.is_match(path))
            .map(|entry| Arc::clone(&entry.levels))
            .collect();
        if matching.is_empty() {
            PathSettings::Unmatched
        } else {
            PathSettings::Overridden(matching)
        }
    }
}

/// What the path-scoped settings of a configuration say about one file.
///
/// Files with equal settings share a bucket, whichever globs selected them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum PathSettings {
    /// No glob selects the file, so the project settings apply.
    #[default]
    Unmatched,
    /// `[lint].exclude` selects it: its configurable diagnostics are off.
    Excluded,
    /// These `[[lint.overrides]]` entries select it, in file order.
    Overridden(Arc<[Arc<LevelTable>]>),
}

impl PathSettings {
    /// The matching entries, the last one first, because it wins.
    fn latest_first(&self) -> impl Iterator<Item = &LevelTable> {
        let entries: &[Arc<LevelTable>] = match self {
            Self::Overridden(entries) => entries,
            Self::Unmatched | Self::Excluded => &[],
        };
        entries.iter().rev().map(|entry| &**entry)
    }

    /// The setting the last entry naming `kind`'s code gives it.
    pub(crate) fn rule(&self, kind: DiagnosticKind) -> Option<Setting> {
        self.latest_first()
            .find_map(|entry| entry.rules.get(kind.code()).copied())
    }

    /// The setting the last entry naming `kind`'s theme gives it.
    pub(crate) fn category(&self, category: &Category) -> Option<Setting> {
        self.latest_first()
            .find_map(|entry| entry.categories.get(category).copied())
    }

    /// The setting of the most specific group that holds `kind`, from the
    /// last entry that sets a group of that specificity.
    pub(crate) fn group(&self, kind: DiagnosticKind) -> Option<Setting> {
        self.latest_first()
            .filter_map(|entry| SeverityOverrides::winning_group(&entry.groups, kind))
            .min_by_key(|(group, _)| group.specificity_rank())
            .map(|(_, setting)| setting)
    }
}
