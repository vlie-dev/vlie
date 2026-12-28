// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Static reverse index from declared suppression names to [`DiagnosticKind`]s.
//!
//! Built lazily once from [`DiagnosticKind::ALL`] on first suppression lookup;
//! files with no suppressions never initialize it (`SPC-0240`, `SPC-0780`).

use std::collections::BTreeMap;
use std::sync::LazyLock;

use smol_str::{SmolStr, format_smolstr};

use super::{DiagnosticKind, SuppressionName, SuppressionTool};

/// Static index from declared suppression names to the diagnostics that
/// declare them, built once from [`DiagnosticKind::ALL`].
pub struct SuppressionIndex {
    /// Indexed token -> `(DiagnosticKind, SuppressionTool)` entries.
    by_name: BTreeMap<SmolStr, Box<[(DiagnosticKind, SuppressionTool)]>>,
    /// Every kind declaring a name of each tool.
    by_tool: BTreeMap<SuppressionTool, Box<[DiagnosticKind]>>,
    /// Checker Framework checker name (before `:` if any) -> kinds.
    checker_prefixes: BTreeMap<&'static str, Box<[DiagnosticKind]>>,
}

static GLOBAL_INDEX: LazyLock<SuppressionIndex> = LazyLock::new(SuppressionIndex::build);

impl SuppressionIndex {
    /// Returns the lazily-initialized global suppression index.
    pub fn global() -> &'static Self {
        &GLOBAL_INDEX
    }

    fn build() -> Self {
        Self::build_from(
            DiagnosticKind::ALL
                .iter()
                .map(|&kind| (kind, kind.suppression_names())),
        )
    }

    pub(crate) fn build_from(
        entries: impl IntoIterator<Item = (DiagnosticKind, &'static [SuppressionName])>,
    ) -> Self {
        let mut by_name: BTreeMap<SmolStr, Vec<(DiagnosticKind, SuppressionTool)>> =
            BTreeMap::new();
        let mut by_tool: BTreeMap<SuppressionTool, Vec<DiagnosticKind>> = BTreeMap::default();
        let mut checker_prefixes: BTreeMap<&'static str, Vec<DiagnosticKind>> = BTreeMap::new();

        for (kind, names) in entries {
            for entry in names {
                push_unique(
                    &mut by_name,
                    SmolStr::new_static(entry.name),
                    kind,
                    entry.tool,
                );
                let kinds = by_tool.entry(entry.tool).or_default();
                if !kinds.contains(&kind) {
                    kinds.push(kind);
                }
                match entry.tool {
                    SuppressionTool::Detekt => {
                        // Canonical detekt declarations use `detekt:<ruleset>:<RuleName>`.
                        // Index the exact ruleset-qualified form (above) plus `RuleName`,
                        // `detekt:RuleName`, and `detekt.RuleName`; reject any other ruleset.
                        if let Some(rule) = detekt_rule_name(entry.name) {
                            push_unique(&mut by_name, SmolStr::new_static(rule), kind, entry.tool);
                            push_unique(
                                &mut by_name,
                                format_smolstr!("detekt:{rule}"),
                                kind,
                                entry.tool,
                            );
                            push_unique(
                                &mut by_name,
                                format_smolstr!("detekt.{rule}"),
                                kind,
                                entry.tool,
                            );
                        }
                    }
                    SuppressionTool::CheckerFramework => {
                        let checker = entry
                            .name
                            .split_once(':')
                            .map_or(entry.name, |(prefix, _)| prefix);
                        let list = checker_prefixes.entry(checker).or_default();
                        if !list.contains(&kind) {
                            list.push(kind);
                        }
                    }
                    _ => {}
                }
            }
        }

        Self {
            by_name: by_name
                .into_iter()
                .map(|(k, v)| (k, v.into_boxed_slice()))
                .collect(),
            by_tool: by_tool
                .into_iter()
                .map(|(tool, kinds)| (tool, kinds.into_boxed_slice()))
                .collect(),
            checker_prefixes: checker_prefixes
                .into_iter()
                .map(|(k, v)| (k, v.into_boxed_slice()))
                .collect(),
        }
    }

    /// Returns the exact `(DiagnosticKind, SuppressionTool)` entries indexed under `name`.
    pub fn declared_entries(&self, name: &str) -> &[(DiagnosticKind, SuppressionTool)] {
        self.by_name.get(name).map_or(&[], Box::as_ref)
    }

    /// Returns every diagnostic kind indexed under `name`, deduplicated in
    /// catalog order.
    pub fn kinds_for(&self, name: &str) -> Vec<DiagnosticKind> {
        let mut out = Vec::new();
        for &(kind, _) in self.declared_entries(name) {
            if !out.contains(&kind) {
                out.push(kind);
            }
        }
        out
    }

    /// Returns whether `name` matches a declared suppression on `kind` in an
    /// annotation (`@SuppressWarnings` or `@Suppress`), including tool-specific
    /// prefixed forms (PMD, Checker Framework, detekt, Sonar `squid:`, diktat).
    pub fn matches_annotation(&self, kind: DiagnosticKind, name: &str) -> bool {
        // 1. Exact indexed name (covers Vlie, ErrorProne, NullAway, SpotBugs,
        //    Sonar java:/kotlin:/squid:/javasecurity:/javabugs:, ktlint,
        //    Eclipse, AndroidLint, detekt exact/ruleset/bare/colon/dot forms,
        //    and bare PMD/diktat/CheckerFramework).
        if self.declared_entries(name).iter().any(|&(k, _)| k == kind) {
            return true;
        }

        // 2. PMD: `PMD` matches every check with a PMD name; `PMD.<Rule>`
        //    matches checks declaring `<Rule>` under PMD.
        if name == "PMD" {
            return self.matches_marker(kind, SuppressionTool::Pmd, None);
        }
        if name.starts_with("PMD.") {
            return self.matches_tool_rule(kind, SuppressionTool::Pmd, name);
        }

        // 3. diktat: `diktat` matches every check with a diktat name.
        if name == "diktat" {
            return self.matches_marker(kind, SuppressionTool::Diktat, None);
        }

        // 4. SonarQube legacy `squid:Sxxxx` alias for `java:Sxxxx`.
        if self.matches_tool_rule(kind, SuppressionTool::Sonar, name) {
            return true;
        }

        // 5. Checker Framework: `checker:key` matches a check declaring
        //    `checker` (exact `checker:key` was checked in step 1); plain
        //    `checker` also matches checks declaring `checker:key`.
        if let Some((checker, key)) = name.split_once(':') {
            return !checker.is_empty()
                && !key.is_empty()
                && self.has_tool_entry(checker, kind, SuppressionTool::CheckerFramework);
        }
        self.checker_prefixes
            .get(name)
            .is_some_and(|kinds| kinds.contains(&kind))
    }

    /// Returns whether `name` matches a `// noinspection` comment on `kind`:
    /// declared [`SuppressionTool::Vlie`] and [`SuppressionTool::AndroidLint`]
    /// names only.
    pub fn matches_comment(&self, kind: DiagnosticKind, name: &str) -> bool {
        self.declared_entries(name).iter().any(|&(k, tool)| {
            k == kind && matches!(tool, SuppressionTool::Vlie | SuppressionTool::AndroidLint)
        })
    }

    /// Returns whether `name` matches an `@SuppressLint` annotation or XML
    /// `tools:ignore` attribute on `kind`: declared
    /// [`SuppressionTool::AndroidLint`] names only.
    pub fn matches_android_lint(&self, kind: DiagnosticKind, name: &str) -> bool {
        self.has_tool_entry(name, kind, SuppressionTool::AndroidLint)
    }

    /// Match a diagnostic by tool membership, optionally restricted to a name
    /// belonging to that tool.
    pub fn matches_marker(
        &self,
        kind: DiagnosticKind,
        tool: SuppressionTool,
        name: Option<&str>,
    ) -> bool {
        match name {
            Some(name) => self.matches_tool_rule(kind, tool, name),
            None => self
                .by_tool
                .get(&tool)
                .is_some_and(|kinds| kinds.contains(&kind)),
        }
    }

    /// Match an exact tool name or a supported alias in that tool's vocabulary.
    fn matches_tool_rule(&self, kind: DiagnosticKind, tool: SuppressionTool, name: &str) -> bool {
        if self.has_tool_entry(name, kind, tool) {
            return true;
        }
        match tool {
            SuppressionTool::Pmd => name
                .strip_prefix("PMD.")
                .is_some_and(|rule| self.has_tool_entry(rule, kind, tool)),
            SuppressionTool::Sonar => name
                .strip_prefix("squid:")
                .filter(|id| !id.is_empty())
                .is_some_and(|id| self.has_tool_entry(&format_smolstr!("java:{id}"), kind, tool)),
            _ => false,
        }
    }

    fn has_tool_entry(&self, name: &str, kind: DiagnosticKind, tool: SuppressionTool) -> bool {
        self.declared_entries(name)
            .iter()
            .any(|&(k, t)| k == kind && t == tool)
    }
}

/// Extracts `<RuleName>` from a canonical detekt declaration
/// `detekt:<ruleset>:<RuleName>`.
pub(crate) fn detekt_rule_name(declared: &str) -> Option<&str> {
    let rest = declared.strip_prefix("detekt:")?;
    let (ruleset, rule) = rest.split_once(':')?;
    if ruleset.is_empty() || rule.is_empty() || rule.contains(':') {
        return None;
    }
    Some(rule)
}

fn push_unique(
    map: &mut BTreeMap<SmolStr, Vec<(DiagnosticKind, SuppressionTool)>>,
    key: SmolStr,
    kind: DiagnosticKind,
    tool: SuppressionTool,
) {
    let entries = map.entry(key).or_default();
    if !entries.contains(&(kind, tool)) {
        entries.push((kind, tool));
    }
}
