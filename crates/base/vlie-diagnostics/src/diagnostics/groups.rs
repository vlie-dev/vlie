// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Built-in diagnostic groups, whose members follow from descriptor metadata.
//!
//! No descriptor names its groups: a group reads a code's theme, language,
//! default level and javac lint category, so a new code joins the right groups
//! with its descriptor alone. A group holds only configurable codes, so no
//! group setting can silence a compiler error or an internal diagnostic.

use std::fmt;
use std::str::FromStr;

use super::{Category, DiagnosticKind, Severity, ThemeKind};
use vlie_core::{Language, closest_name};

macro_rules! tiers {
    ($( $(#[$doc:meta])* $variant:ident = $name:literal, [$($theme:ident),+]; )*) => {
        /// A set of advisory themes that users switch as one, such as `style`.
        #[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum Tier {
            $( $(#[$doc])* $variant, )*
        }

        impl Tier {
            /// Every tier.
            pub const ALL: &'static [Tier] = &[ $( Tier::$variant, )* ];

            /// The tier's spelling in a group name.
            pub fn name(self) -> &'static str {
                match self { $( Tier::$variant => $name, )* }
            }

            /// The advisory themes of this tier.
            pub fn themes(self) -> &'static [Category] {
                match self { $( Tier::$variant => &[ $( Category::$theme, )+ ], )* }
            }
        }
    };
}

tiers! {
    /// Findings that mean the code most likely computes a wrong result or fails.
    Correctness = "correctness", [EqualityAndComparison, NumericPitfalls,
        StringsFormatsAndPatterns, CollectionsArraysAndOptionals, IgnoredResultsAndApiMisuse];
    /// Findings that can be intended but mislead a reader or hide a bug.
    Suspicious = "suspicious", [ControlFlowAndConditions, ShadowingAndHiding,
        InheritanceAndInitializationOrder, ExceptionHandling];
    /// Advisory nullness checks.
    Nullness = "nullness", [Nullness];
    /// Unused, redundant and simplifiable code.
    Unused = "unused", [UnusedCode, RedundantDeclarations, RedundantSyntaxAndQualifiers,
        SimplifiableExpressions, SimplifiableLibraryCalls];
    /// Naming, layout and idiom.
    Style = "style", [NamingConventions, FormattingAndDeclarationStyle, DiscouragedConstructs,
        IdiomaticAlternatives, IdiomaticLibraryCalls];
    /// Avoidable runtime cost.
    Performance = "performance", [Performance];
    /// Threads and shared state.
    Concurrency = "concurrency", [Concurrency];
    /// Resources that must be closed or released.
    Resources = "resources", [Resources];
    /// Serialization hazards.
    Serialization = "serialization", [Serialization];
    /// Security hazards.
    Security = "security", [Security];
    /// Legacy APIs and platform usage to move away from.
    Migration = "migration", [LegacyApiMigration, PlatformAndApiUsage];
    /// Documentation comments.
    Javadoc = "javadoc", [DocumentationComments];
    /// The design of types and members.
    Design = "design", [Design];
}

/// A language that narrows a group, spelled as the `java/` or `kotlin/` prefix.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GroupLanguage {
    /// The `J` codes.
    Java,
    /// The `K` codes.
    Kotlin,
}

impl GroupLanguage {
    const ALL: [GroupLanguage; 2] = [GroupLanguage::Java, GroupLanguage::Kotlin];

    fn name(self) -> &'static str {
        match self {
            Self::Java => "java",
            Self::Kotlin => "kotlin",
        }
    }

    fn language(self) -> Language {
        match self {
            Self::Java => Language::Java,
            Self::Kotlin => Language::Kotlin,
        }
    }
}

/// A `javac -Xlint` category that at least one configurable descriptor names.
///
/// A group is part of the configuration, which many compilations share, so a
/// code belongs to its category in the newest javac Vlie supports, whatever
/// javac a compilation uses.
///
/// Only [`DiagnosticGroup::parse`] and [`DiagnosticGroup::all`] build one.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct XlintCategory(&'static str);

impl XlintCategory {
    /// The category as `javac -Xlint:<category>` spells it.
    pub fn name(self) -> &'static str {
        self.0
    }

    /// The category of `kind`, unless its `javac_lint()` is no `-Xlint`
    /// category: `always` marks a warning javac prints with none, and a value
    /// that starts with `-` names an option of its own.
    fn of(kind: DiagnosticKind) -> Option<Self> {
        kind.javac_lint()
            .filter(|lint| *lint != "always" && !lint.starts_with('-'))
            .map(Self)
    }

    /// Every category with a member, sorted by name.
    fn all() -> Vec<Self> {
        let mut all: Vec<Self> = DiagnosticKind::ALL
            .iter()
            .filter(|kind| kind.configurable())
            .filter_map(|&kind| Self::of(kind))
            .collect();
        all.sort_unstable_by_key(|category| category.0);
        all.dedup();
        all
    }
}

/// A built-in diagnostic group.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DiagnosticGroup {
    /// `<tier>`, `java/<tier>` or `kotlin/<tier>`.
    Tier {
        /// The tier whose themes the group holds.
        tier: Tier,
        /// The one language the group holds, or `None` for both.
        language: Option<GroupLanguage>,
    },
    /// `all-advisories`, `java/advisories` or `kotlin/advisories`: every
    /// advisory theme.
    Advisories {
        /// The one language the group holds, or `None` for both.
        language: Option<GroupLanguage>,
    },
    /// `compiler-warnings`: the codes of compiler-rule themes whose default
    /// level is a warning.
    CompilerWarnings,
    /// `xlint:<category>`.
    Xlint(XlintCategory),
}

/// A group name that names no built-in group.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("unknown diagnostic group `{name}`; did you mean `{suggestion}`?")]
pub struct UnknownGroup {
    /// The name as it was written.
    pub name: String,
    /// The valid name with the fewest edits from it.
    pub suggestion: String,
}

impl DiagnosticGroup {
    /// Every built-in group.
    pub fn all() -> impl Iterator<Item = DiagnosticGroup> {
        let languages = std::iter::once(None).chain(GroupLanguage::ALL.map(Some));
        languages
            .flat_map(|language| {
                Tier::ALL
                    .iter()
                    .map(move |&tier| Self::Tier { tier, language })
                    .chain([Self::Advisories { language }])
            })
            .chain([Self::CompilerWarnings])
            .chain(XlintCategory::all().into_iter().map(Self::Xlint))
    }

    /// The group spelled `name`, which [`Display`](fmt::Display) writes back.
    ///
    /// # Errors
    ///
    /// [`UnknownGroup`], with the closest valid name, when `name` spells no
    /// group.
    pub fn parse(name: &str) -> Result<Self, UnknownGroup> {
        if let Some(group) = Self::all().find(|group| group.to_string() == name) {
            return Ok(group);
        }
        let known = Self::all().map(|group| group.to_string());
        Err(UnknownGroup {
            name: name.to_owned(),
            // `all()` always yields `compiler-warnings`, so a name is closest.
            suggestion: closest_name(name, known).unwrap_or_default(),
        })
    }

    /// Whether `kind` is a member. No non-configurable code is, which covers
    /// every `Category::Internal` code.
    pub fn contains(self, kind: DiagnosticKind) -> bool {
        if !kind.configurable() {
            return false;
        }
        let category = kind.category();
        let speaks = |language: Option<GroupLanguage>| {
            language.is_none_or(|language| language.language() == kind.language())
        };
        match self {
            Self::Tier { tier, language } => tier.themes().contains(&category) && speaks(language),
            Self::Advisories { language } => {
                category.kind() == Some(ThemeKind::Advisory) && speaks(language)
            }
            Self::CompilerWarnings => {
                category.kind() == Some(ThemeKind::CompilerRule)
                    && kind.default_severity() == Severity::Warning
            }
            Self::Xlint(xlint) => XlintCategory::of(kind) == Some(xlint),
        }
    }

    /// The group's codes, in descriptor order.
    pub fn members(self) -> impl Iterator<Item = DiagnosticKind> {
        DiagnosticKind::ALL
            .iter()
            .copied()
            .filter(move |&kind| self.contains(kind))
    }

    /// Precedence rank within `[lint.groups]`; a smaller number is more
    /// specific: language-scoped or `xlint:` (0) > tier (1) > broad (2).
    pub(crate) fn specificity_rank(self) -> u8 {
        match self {
            Self::Tier {
                language: Some(_), ..
            }
            | Self::Advisories { language: Some(_) }
            | Self::Xlint(_) => 0,
            Self::Tier { language: None, .. } => 1,
            Self::Advisories { language: None } | Self::CompilerWarnings => 2,
        }
    }
}

impl FromStr for DiagnosticGroup {
    type Err = UnknownGroup;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::parse(name)
    }
}

impl fmt::Display for DiagnosticGroup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let prefix = |f: &mut fmt::Formatter<'_>, language: Option<GroupLanguage>| match language {
            Some(language) => write!(f, "{}/", language.name()),
            None => Ok(()),
        };
        match *self {
            Self::Tier { tier, language } => {
                prefix(f, language)?;
                f.write_str(tier.name())
            }
            Self::Advisories { language: None } => f.write_str("all-advisories"),
            Self::Advisories { language } => {
                prefix(f, language)?;
                f.write_str("advisories")
            }
            Self::CompilerWarnings => f.write_str("compiler-warnings"),
            Self::Xlint(xlint) => write!(f, "xlint:{}", xlint.name()),
        }
    }
}
