// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The names other tools and Vlie give a diagnostic, and the spellings of them
//! that silence it (`SPC-0240`, `SPC-0780`).

/// The tool whose suppression vocabulary owns a declared suppression name
/// (`SPC-0240`, `SPC-0250`, `SPC-0780`, `REQ-3415`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SuppressionTool {
    /// A neutral existing name or a Vlie synonym shown in documentation and
    /// accepted in `@SuppressWarnings`, `@Suppress`, and `// noinspection`.
    Vlie,
    /// Error Prone check name (e.g., `UnusedVariable`).
    ErrorProne,
    /// NullAway suppression name (e.g., `NullAway`).
    NullAway,
    /// Checker Framework checker or `checker:key` name (e.g., `nullness`).
    CheckerFramework,
    /// PMD rule name (matched bare, as `PMD.<Rule>`, or by `PMD`).
    Pmd,
    /// Semgrep rule ID.
    Semgrep,
    /// DeepSource issue short code.
    DeepSource,
    /// Checkstyle check name.
    Checkstyle,
    /// SpotBugs bug pattern or abbreviation (e.g., `DLS_DEAD_LOCAL_STORE`).
    SpotBugs,
    /// SonarQube rule key (e.g., `java:S1481`, `kotlin:S1128`, `squid:S1481`,
    /// `javasecurity:S...`, `javabugs:S...`).
    Sonar,
    /// detekt rule name or alias (matched bare, as `detekt:RuleName`,
    /// `detekt.RuleName`, or `detekt:<ruleset>:RuleName`).
    Detekt,
    /// ktlint rule name in `@Suppress` (e.g., `ktlint:standard:no-unused-imports`).
    Ktlint,
    /// diktat rule name (matched as `RULE_NAME` or by `diktat`).
    Diktat,
    /// Eclipse JDT warning token (e.g., `static-access`, `resource`, `nls`).
    Eclipse,
    /// Android Lint issue ID (accepted in `@SuppressLint`, `@SuppressWarnings`,
    /// `@Suppress`, and `// noinspection`).
    AndroidLint,
}

/// One declared suppression name on a diagnostic descriptor, paired with the
/// tool vocabulary that defines it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct SuppressionName {
    /// The tool that owns this name.
    pub tool: SuppressionTool,
    /// The exact case-sensitive token declared for the diagnostic.
    pub name: &'static str,
}

/// A suppression spelling read from source, with the vocabulary of its
/// annotation or comment. This boundary matches declared tool names;
/// the diagnostic supplies its separate code, severity and compiler rules.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SuppressionSpelling<'a> {
    /// A Java `@SuppressWarnings` or Kotlin `@Suppress` entry.
    Annotation(&'a str),
    /// A `// noinspection` entry, also used by named Vlie markers.
    Comment(&'a str),
    /// An Android `@SuppressLint` or XML `tools:ignore` entry.
    AndroidLint(&'a str),
    /// A tool-specific marker. `None` names every rule of that tool.
    Marker {
        /// The vocabulary selected by the marker.
        tool: SuppressionTool,
        /// The optional rule named by the marker.
        name: Option<&'a str>,
    },
}

impl SuppressionSpelling<'_> {
    /// Whether this spelling matches any of the diagnostic's declared names.
    /// A match never uses the names of another diagnostic or tool, except
    /// for the explicitly shared annotation and inspection vocabularies.
    pub fn matches(self, declared: &[SuppressionName]) -> bool {
        declared.iter().any(|entry| match self {
            Self::Annotation(name) => entry.matches_annotation(name),
            Self::Comment(name) => {
                entry.name == name
                    && matches!(
                        entry.tool,
                        SuppressionTool::Vlie | SuppressionTool::AndroidLint
                    )
            }
            Self::AndroidLint(name) => {
                entry.name == name && entry.tool == SuppressionTool::AndroidLint
            }
            Self::Marker { tool, name } => entry.matches_marker(tool, name),
        })
    }
}

impl SuppressionName {
    /// Returns whether an entry `name` of a suppression annotation
    /// (`@SuppressWarnings` or `@Suppress`) silences what declares this name.
    ///
    /// Besides the spellings `matches_marker` takes,
    /// `PMD` and `diktat` silence every check that declares a name of that
    /// tool, `checker:key` one that declares the Checker Framework's `checker`
    /// and `checker` one that declares a `checker:key`.
    fn matches_annotation(self, name: &str) -> bool {
        if self.names_rule(name) {
            return true;
        }
        match self.tool {
            SuppressionTool::Pmd => name == "PMD",
            SuppressionTool::Diktat => name == "diktat",
            SuppressionTool::CheckerFramework => match name.split_once(':') {
                Some((checker, key)) => !key.is_empty() && checker == self.name,
                None => self
                    .name
                    .split_once(':')
                    .is_some_and(|(checker, _)| checker == name),
            },
            _ => false,
        }
    }

    /// Returns whether a comment marker of `tool` silences what declares this
    /// name: a bare one (`None`) every check that declares a name of the tool,
    /// and one that lists `name` a check that declares that rule.
    fn matches_marker(self, tool: SuppressionTool, name: Option<&str>) -> bool {
        self.tool == tool && name.is_none_or(|name| self.names_rule(name))
    }

    /// Whether `name` is this name or another spelling its tool takes for the
    /// same rule: `PMD.<Rule>`, SonarQube's former `squid:S<n>` for
    /// `java:S<n>`, and detekt's `<Rule>`, `detekt:<Rule>` and `detekt.<Rule>`
    /// for `detekt:<ruleset>:<Rule>`.
    fn names_rule(self, name: &str) -> bool {
        if self.name == name {
            return true;
        }
        match self.tool {
            SuppressionTool::Pmd => name.strip_prefix("PMD.") == Some(self.name),
            SuppressionTool::Sonar => name
                .strip_prefix("squid:")
                .filter(|id| !id.is_empty())
                .is_some_and(|id| self.name.strip_prefix("java:") == Some(id)),
            SuppressionTool::Detekt => detekt_rule_name(self.name).is_some_and(|rule| {
                let bare = name
                    .strip_prefix("detekt:")
                    .or_else(|| name.strip_prefix("detekt."))
                    .unwrap_or(name);
                bare == rule
            }),
            _ => false,
        }
    }
}

/// The `<Rule>` of a detekt name declared as `detekt:<ruleset>:<Rule>`.
fn detekt_rule_name(declared: &str) -> Option<&str> {
    let (ruleset, rule) = declared.strip_prefix("detekt:")?.split_once(':')?;
    (!ruleset.is_empty() && !rule.is_empty() && !rule.contains(':')).then_some(rule)
}
