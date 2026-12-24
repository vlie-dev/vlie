// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::{Category, Counterpart, DiagnosticKind, Severity};

/// Whether javac enables a lint category before applying explicit `-Xlint`
/// switches. The compiler's defaults vary by release and preview mode.
/// A descriptor separately states whether its condition can occur by default.
pub fn javac_default_lint(category: &str, release: crate::JavaVersion, preview: bool) -> bool {
    match category {
        "dep-ann" => release >= crate::JavaVersion(9),
        "strictfp" => release >= crate::JavaVersion::V17,
        "preview" => !preview,
        "always"
        | "requires-transitive-automatic"
        | "opens"
        | "module"
        | "removal"
        | "identity"
        | "incubating"
        | "options" => true,
        _ => false,
    }
}

/// The theme recorded when the code was allocated.
pub(super) fn assigned_category(code: &str) -> Category {
    let mm: u8 = code[1..3]
        .parse()
        .unwrap_or_else(|e| unreachable!("code {code} has non-numeric MM digits: {e}"));
    Category::from_mm(mm)
        .unwrap_or_else(|| unreachable!("no category mapping for code {code} (MM={mm})"))
}

impl DiagnosticKind {
    /// Returns whether kotlinc reports this warning only under `-Wextra`,
    /// so a module whose compiler arguments carry it runs the check at its
    /// default level while every other module leaves it off.
    pub fn kotlinc_extra_warning(self) -> bool {
        matches!(
            self,
            Self::KUnusedVariable
                | Self::KVariableNeverRead
                | Self::KAssignedValueIsNeverRead
                | Self::KVariableInitializerIsRedundant
                | Self::KRedundantReturnUnitType
                | Self::KRedundantSetterParameterType
        )
    }

    /// Returns whether kotlinc reports this warning only through its
    /// experimental checkers (`-Xuse-fir-experimental-checkers`), so a module
    /// whose compiler arguments carry that flag runs the check at its default
    /// level while every other module leaves it off.
    pub fn kotlinc_experimental_checker(self) -> bool {
        matches!(self, Self::KEmptyRange)
    }

    /// Returns the language whose source this diagnostic is about, from its
    /// code's letter: `J` for Java and `K` for Kotlin, a script included.
    pub fn language(self) -> crate::Language {
        if self.code().starts_with('K') {
            crate::Language::Kotlin
        } else {
            crate::Language::Java
        }
    }

    /// Returns the level this diagnostic has before any config override, with no
    /// language feature enabled. The descriptor's level rule decides it, never
    /// the code string.
    pub fn default_severity(self) -> Severity {
        self.level_rule().base()
    }

    /// Returns the level this diagnostic has before any config override, in a
    /// file whose enabled language features `feature_enabled` reports
    /// (REQ-3418). Only a [`LevelRule::Gated`](super::LevelRule::Gated)
    /// descriptor asks about a feature.
    pub fn level(self, feature_enabled: impl Fn(&str) -> bool) -> Severity {
        self.level_rule().resolve(feature_enabled)
    }

    /// Returns whether `.vlie.toml` may disable or change this diagnostic's
    /// level, with no language feature enabled: [`Self::configurable_at`] its
    /// [default level](Self::default_severity).
    pub fn configurable(self) -> bool {
        self.configurable_at(self.default_severity())
    }

    /// Returns whether `.vlie.toml` may disable or change this diagnostic's
    /// level in a file where its level, before any override, is `base`.
    ///
    /// A diagnostic at error level for a condition the compiler also rejects is
    /// fixed, because silencing it would let `vlie check` pass code that can't
    /// build. Every other diagnostic, including an error the compiler doesn't
    /// report, can be silenced (REQ-3425), except an internal one, which
    /// says that Vlie left part of a file unanalyzed, so silencing it would
    /// hide that the file's other results are incomplete. An error javac
    /// reports only under an option of its own, whose lint category names
    /// that option, such as `-Xdoclint`, can be turned on and off, because
    /// javac builds the code without the option. A diagnostic whose level
    /// depends on a language feature is configurable in a file where it is a
    /// warning and fixed in one where it is a compiler error.
    pub fn configurable_at(self, base: Severity) -> bool {
        // The model's staleness is a condition of the workspace that REQ-1132
        // requires Vlie to state, not advice a lint setting turns off.
        if self.category() == Category::Internal || self == Self::ProjectModelStale {
            return false;
        }
        base != Severity::Error
            || self.counterpart() == Counterpart::VlieOnly
            || self.javac_lint().is_some_and(|lint| lint.starts_with('-'))
    }

    /// Returns whether a suppression entry naming `name` by code, as
    /// `@Suppress`, `@SuppressWarnings` and `// noinspection` all can,
    /// silences this diagnostic in a file where its level before any
    /// override is `base`: a diagnostic configurable there answers to its
    /// code (REQ-1267, REQ-1268, REQ-3412).
    pub fn suppressed_by_code(self, name: &str, base: Severity) -> bool {
        self.configurable_at(base) && self.code() == name
    }

    /// Returns whether a `@SuppressWarnings` entry naming `name` silences this
    /// diagnostic in a file where its level before any override is `base`, as
    /// javac reads one: by its code, or for a Java warning by its javac lint
    /// category or the category's alias, `synchronization` for `identity`,
    /// except `text-blocks`, which javac never lets an annotation silence
    /// (REQ-3434). A comment is no javac suppression, so only an annotation
    /// reads lint categories.
    pub fn suppressed_by_lint_or_code(self, name: &str, base: Severity) -> bool {
        self.suppressed_by_code(name, base)
            || (self.configurable_at(base)
                && self.javac_lint().is_some_and(|lint| {
                    (lint == name || (lint == "identity" && name == "synchronization"))
                        && !matches!(lint, "text-blocks" | "always")
                }))
    }

    /// Returns whether a Kotlin `@Suppress` entry silences this diagnostic at
    /// its level before configuration, `base`. Vlie codes match exactly and
    /// kotlinc counterpart names match ignoring ASCII case (REQ-3427).
    pub fn suppressed_by_kotlinc_or_code(self, name: &str, base: Severity) -> bool {
        self.configurable_at(base)
            && (self.code() == name
                || match self.counterpart() {
                    Counterpart::Kotlinc(names) => {
                        names.iter().any(|key| key.eq_ignore_ascii_case(name))
                    }
                    _ => false,
                })
    }
}
