// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Sandboxed evaluation of repository Starlark rule files (`SPC-0330`).
//!
//! A repository rule file is plain `.star` source with no manifest and no build
//! step (`REQ-1433`). It evaluates in the same sandboxed Starlark globals,
//! dialect (no `load`), parser bounds, and tick/heap budgets as processor
//! plugins, with no filesystem, network, clock, or random-number builtin
//! (`REQ-1399`).

use smol_str::SmolStr;
use starlark::environment::{FrozenModule, Module};

use crate::engine::{LoadError, evaluate_in, parse};

/// One bundled repository rule file compiled into the binary.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct BundledRuleSource {
    /// Logical relative path identifying the bundled rule file.
    pub path: &'static str,
    /// The UTF-8 Starlark source text.
    pub source: &'static str,
}

/// Bundled repository rule files compiled into the Vlie binary, in order.
pub const BUNDLED_RULES: &[BundledRuleSource] = &[];

/// A repository `.star` rule file that has been parsed, evaluated in the
/// sandboxed plugin globals under the default budget, and frozen.
pub struct RuleModule {
    name: SmolStr,
    module: FrozenModule,
}

impl std::fmt::Debug for RuleModule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RuleModule")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl RuleModule {
    /// Parses, evaluates, and freezes `source` as a repository rule file named
    /// `name`, using the same sandboxed globals, dialect, parser bounds, and
    /// default [`crate::Budget`] as processor plugins.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError::TooLarge`], [`LoadError::TooDeep`],
    /// [`LoadError::Budget`], or [`LoadError::Starlark`] when parsing or
    /// evaluation fails.
    pub fn load(name: &str, source: &str) -> Result<Self, LoadError> {
        let ast = parse(name, source)?;
        let module = Module::with_temp_heap(|module| {
            evaluate_in(&module, ast)?;
            module
                .freeze()
                .map_err(|e| LoadError::Starlark(format!("{e:?}")))
        })?;
        Ok(Self {
            name: SmolStr::new(name),
            module,
        })
    }

    /// The file name or relative path this rule module was loaded from.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The frozen Starlark module produced by evaluating the rule file.
    #[must_use]
    pub fn module(&self) -> &FrozenModule {
        &self.module
    }

    /// Sorted names of the top-level symbols exported by this rule file.
    #[must_use]
    pub fn exported_names(&self) -> Vec<SmolStr> {
        let mut names: Vec<SmolStr> = self
            .module
            .names()
            .map(|n| SmolStr::new(n.as_str()))
            .collect();
        names.sort();
        names
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::manifest::MAX_SOURCE_BYTES;

    /// Reviewed list of every global symbol exposed to repository rule files:
    /// Starlark standard globals plus `struct`, with no filesystem, network,
    /// clock, or random-number builtins (`REQ-1399`).
    const REVIEWED_RULE_GLOBALS: &[&str] = &[
        "False",
        "None",
        "True",
        "abs",
        "all",
        "any",
        "bool",
        "bytes",
        "chr",
        "dict",
        "dir",
        "enumerate",
        "fail",
        "float",
        "getattr",
        "hasattr",
        "hash",
        "int",
        "len",
        "list",
        "max",
        "min",
        "ord",
        "range",
        "repr",
        "reversed",
        "sorted",
        "str",
        "struct",
        "tuple",
        "type",
        "zip",
    ];

    /// REQ-1433: a repository rule file loads directly from Starlark source
    /// with no manifest and no build step.
    #[test]
    fn rule_file_evaluates_without_manifest_or_build_step() {
        let source = r#"
RULE_ID = "team.no-println"

def check_name(name):
    return name == "println"

METADATA = struct(id = RULE_ID, severity = "warning")
"#;
        let loaded = RuleModule::load(".vlie/rules/no_println.star", source).unwrap();
        assert_eq!(loaded.name(), ".vlie/rules/no_println.star");
        assert_eq!(
            loaded.exported_names(),
            vec![
                SmolStr::new("METADATA"),
                SmolStr::new("RULE_ID"),
                SmolStr::new("check_name"),
            ]
        );
    }

    /// REQ-1399: static check listing every rule-file global (and its
    /// documented parameters and members) to verify no filesystem, network,
    /// clock, or random-number builtin is exposed.
    #[test]
    fn rule_file_globals_expose_no_ambient_capabilities() {
        let exposed = crate::engine::exposed_rule_symbols();
        let names: BTreeSet<&str> = exposed.iter().map(|s| s.name.as_str()).collect();
        let reviewed: BTreeSet<&str> = REVIEWED_RULE_GLOBALS.iter().copied().collect();
        let unreviewed: Vec<_> = names.difference(&reviewed).collect();
        assert!(
            unreviewed.is_empty(),
            "unreviewed rule-file globals: {unreviewed:?}"
        );
        let missing: Vec<_> = reviewed.difference(&names).collect();
        assert!(
            missing.is_empty(),
            "expected rule-file globals missing: {missing:?}"
        );

        let forbidden_words = [
            "file",
            "fs",
            "open",
            "path",
            "read",
            "write",
            "net",
            "http",
            "socket",
            "url",
            "time",
            "clock",
            "date",
            "datetime",
            "now",
            "rand",
            "random",
            "env",
            "os",
            "sys",
            "exec",
            "proc",
            "shell",
            "subprocess",
            "io",
        ];
        let forbidden_substrings = [
            "file",
            "http",
            "socket",
            "clock",
            "datetime",
            "random",
            "exec",
            "shell",
            "subprocess",
        ];

        for symbol in &exposed {
            for ident in std::iter::once(&symbol.name)
                .chain(&symbol.parameters)
                .chain(&symbol.members)
            {
                let lower = ident.to_ascii_lowercase();
                for segment in lower.split('_') {
                    assert!(
                        !forbidden_words.contains(&segment),
                        "rule-file global `{}` exposes forbidden capability via `{ident}` (matched word `{segment}`)",
                        symbol.name
                    );
                }
                for word in forbidden_substrings {
                    assert!(
                        !lower.contains(word),
                        "rule-file global `{}` exposes forbidden capability via `{ident}` (matched `{word}`)",
                        symbol.name
                    );
                }
            }
        }

        // Ambient names and `load(...)` must fail to evaluate in a rule file.
        for ambient in [
            "open",
            "os",
            "sys",
            "io",
            "time",
            "datetime",
            "random",
            "getenv",
            "environ",
            "exec",
            "eval",
            "subprocess",
            "socket",
            "http",
            "urllib",
            "read_file",
            "write_file",
            "__import__",
        ] {
            let source = format!("X = {ambient}\n");
            assert!(
                matches!(
                    RuleModule::load("rule.star", &source),
                    Err(LoadError::Starlark(_))
                ),
                "`{ambient}` must be unbound in a rule file"
            );
        }
        assert!(matches!(
            RuleModule::load("rule.star", "load(\"other.star\", \"x\")\n"),
            Err(LoadError::Starlark(_))
        ));
    }

    #[test]
    fn rule_file_respects_size_depth_and_budget_limits() {
        let oversized = format!("#{}\n", "x".repeat(MAX_SOURCE_BYTES));
        assert!(matches!(
            RuleModule::load("big.star", &oversized),
            Err(LoadError::TooLarge)
        ));

        let deep = format!("X = {}{}\n", "[".repeat(600), "]".repeat(600));
        assert!(matches!(
            RuleModule::load("deep.star", &deep),
            Err(LoadError::TooDeep)
        ));

        let over_ticks = "X = [0 for i in range(2147483647) if False]\n";
        assert!(matches!(
            RuleModule::load("slow.star", over_ticks),
            Err(LoadError::Budget)
        ));

        let over_heap = "X = [0] * 4000000\n";
        assert!(matches!(
            RuleModule::load("mem.star", over_heap),
            Err(LoadError::Budget)
        ));
    }
}
