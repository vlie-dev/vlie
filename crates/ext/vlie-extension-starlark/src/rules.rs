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

