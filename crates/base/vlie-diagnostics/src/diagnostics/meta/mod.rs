// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::{Category, Counterpart, DiagnosticKind, Severity, SuppressionIndex, SuppressionTool};

/// Whether javac enables a lint category before applying explicit `-Xlint`
/// switches. The compiler's defaults vary by release and preview mode.
/// A descriptor separately states whether its condition can occur by default.
pub fn javac_default_lint(category: &str, release: vlie_core::JavaVersion, preview: bool) -> bool {
    match category {
        "dep-ann" => release >= vlie_core::JavaVersion(9),
        "strictfp" => release >= vlie_core::JavaVersion::V17,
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
pub fn assigned_category(code: &str) -> Category {
    let mm: u8 = code[1..3]
        .parse()
        .unwrap_or_else(|e| unreachable!("code {code} has non-numeric MM digits: {e}"));
    Category::from_mm(mm)
        .unwrap_or_else(|| unreachable!("no category mapping for code {code} (MM={mm})"))
}

impl DiagnosticKind {
    /// Returns the lint category that switches this warning in the javac of
    /// version `compiler`: [`DiagnosticKind::javac_lint`], except for the two
    /// notes on a missing enum constant of a class file. javac 27 reports
    /// them under `-Xlint:classfile`, and every javac before it with no
    /// option, which `always` states.
    pub fn javac_lint_at(self, compiler: vlie_core::JavaVersion) -> Option<&'static str> {
        match self {
            Self::UnknownEnumConstantReason | Self::UnknownEnumConstant
                if compiler < vlie_core::JavaVersion::V27 =>
            {
                Some("always")
            }
            _ => self.javac_lint(),
        }
    }

    /// Returns whether kotlinc reports this warning only under `-Wextra`,
    /// so a module whose compiler arguments carry it runs the check at its
    /// default level while every other module leaves it off.
    pub fn kotlinc_extra_warning(self) -> bool {
        matches!(
            self,
            Self::KUnreachableCode
                | Self::KUnusedVariable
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
    pub fn language(self) -> vlie_core::Language {
        if self.code().starts_with('K') {
            vlie_core::Language::Kotlin
        } else {
            vlie_core::Language::Java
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

    /// Returns whether a `@SuppressWarnings` entry naming `name` silences this
    /// diagnostic in a file where its level before any override is `base`: by
    /// its code, by its javac lint category (including `synchronization` for
    /// `identity`, excluding `text-blocks` and `always`, REQ-3434), by `"all"`
    /// for configurable `vlie_only` diagnostics (matching JDK 25 javac, which
    /// leaves compiler warnings visible under `"all"`), or by any declared
    /// suppression name or tool-specific form (`REQ-7140`).
    pub fn suppressed_by_lint_or_code(self, name: &str, base: Severity) -> bool {
        if !self.configurable_at(base) {
            return false;
        }
        if self.code() == name {
            return true;
        }
        if self.javac_lint().is_some_and(|lint| {
            (lint == name || (lint == "identity" && name == "synchronization"))
                && !matches!(lint, "text-blocks" | "always")
        }) {
            return true;
        }
        if name == "all" && self.counterpart() == Counterpart::VlieOnly {
            return true;
        }
        // javac's doclint reads `doclint` and `doclint:group,...`, which
        // silence its warnings alone.
        if base == Severity::Warning
            && let Some(group) = self.doclint_group()
            && (name == "doclint"
                || name
                    .strip_prefix("doclint:")
                    .is_some_and(|groups| groups.split(',').any(|g| g == group)))
        {
            return true;
        }
        SuppressionIndex::global().matches_annotation(self, name)
    }

    /// Returns whether a Kotlin `@Suppress` entry silences this diagnostic at
    /// its level before configuration, `base`: Vlie codes match exactly,
    /// kotlinc counterpart names match ignoring ASCII case (REQ-3427),
    /// `"warnings"` and `"infos"` silence kotlinc's diagnostics of that level
    /// as kotlinc's severity names do, `"all"`
    /// silences configurable `vlie_only` diagnostics (matching kotlinc, which
    /// leaves compiler warnings visible under `"all"`), and declared
    /// suppression names and tool-specific forms match case-sensitively
    /// (`REQ-7140`).
    ///
    /// Invisible-access, unimplemented-abstract-member and opt-in usage errors
    /// are non-configurable and answer to their kotlinc names alone:
    /// kotlinc builds the code that names it, and doesn't know a Vlie code.
    pub fn suppressed_by_kotlinc_or_code(self, name: &str, base: Severity) -> bool {
        self.suppressed_by_kotlinc_counterpart_or_code(self.counterpart(), name, base)
    }

    pub(crate) fn suppressed_by_kotlinc_counterpart_or_code(
        self,
        counterpart: Counterpart,
        name: &str,
        base: Severity,
    ) -> bool {
        let kotlinc_name = matches!(
            counterpart,
            Counterpart::Kotlinc(names) if names.iter().any(|key| key.eq_ignore_ascii_case(name))
        );
        if !self.configurable_at(base) {
            return kotlinc_name && self.is_kotlinc_suppressible_error();
        }
        // kotlinc keeps the case of its two severity names and upper-cases
        // every other name (`AbstractDiagnosticCollector`).
        let every_of_severity = matches!(counterpart, Counterpart::Kotlinc(_))
            && matches!(
                (name, base),
                ("warnings", Severity::Warning) | ("infos", Severity::Information)
            );
        kotlinc_name
            || every_of_severity
            || self.code() == name
            || (name == "all" && counterpart == Counterpart::VlieOnly)
            || SuppressionIndex::global().matches_annotation(self, name)
    }

    /// Whether this is a Kotlin front-end error that kotlinc compiles and
    /// accepts under `@Suppress("<KOTLINC_NAME>")`.
    fn is_kotlinc_suppressible_error(self) -> bool {
        matches!(
            self,
            Self::KInvisibleReference
                | Self::KInvisibleSetter
                | Self::KInaccessibleType
                | Self::KAbstractMemberNotImplemented
                | Self::KOptInUsageError
        )
    }

    /// Returns whether a `// noinspection` comment token silences this
    /// diagnostic at its level before configuration, `base`: by its code, or
    /// by a declared [`SuppressionTool::Vlie`](super::SuppressionTool::Vlie) or
    /// [`SuppressionTool::AndroidLint`](super::SuppressionTool::AndroidLint)
    /// name (REQ-1268, REQ-7140).
    pub fn suppressed_by_comment(self, name: &str, base: Severity) -> bool {
        if !self.configurable_at(base) {
            return false;
        }
        self.code() == name || SuppressionIndex::global().matches_comment(self, name)
    }

    /// Whether a same-line or range marker suppresses this advisory. `None`
    /// matches all declared names of the marker's tool (or all configurable
    /// Vlie-only diagnostics for a [`SuppressionTool::Vlie`] marker).
    pub fn suppressed_by_marker(
        self,
        tool: SuppressionTool,
        name: Option<&str>,
        base: Severity,
    ) -> bool {
        if !self.configurable_at(base) || self.counterpart() != Counterpart::VlieOnly {
            return false;
        }
        if tool == SuppressionTool::Vlie {
            return name.is_none_or(|name| self.suppressed_by_comment(name, base));
        }
        SuppressionIndex::global().matches_marker(self, tool, name)
    }

    /// Returns whether an `@SuppressLint` entry silences this diagnostic at
    /// its level before configuration, `base`: by its code or by a declared
    /// [`SuppressionTool::AndroidLint`](super::SuppressionTool::AndroidLint)
    /// name (`REQ-7140`).
    pub fn suppressed_by_android_lint(self, name: &str, base: Severity) -> bool {
        if !self.configurable_at(base) {
            return false;
        }
        self.code() == name || SuppressionIndex::global().matches_android_lint(self, name)
    }
}
