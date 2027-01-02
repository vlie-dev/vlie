// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inputs several test modules install.

use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use vlie_diagnostics::Severity;
use vlie_salsa::{CompilationId, DiagnosticsConfig, SharedArtifacts, VlieDatabase};

/// The configuration of a project that sets nothing.
pub(crate) fn default_config(db: &VlieDatabase) -> DiagnosticsConfig {
    config_with_rules(db, &[])
}

/// A configuration whose `[lint.rules]` gives each code of `rules` a level, or
/// turns it off with `None`.
pub(crate) fn config_with_rules(
    db: &VlieDatabase,
    rules: &[(&str, Option<Severity>)],
) -> DiagnosticsConfig {
    let off = rules.iter().filter(|(_, level)| level.is_none());
    let levels = rules
        .iter()
        .filter_map(|&(code, level)| Some((code.to_owned(), level?)));
    DiagnosticsConfig::new(
        db,
        off.map(|(code, _)| (*code).to_owned()).collect(),
        BTreeSet::new(),
        levels.collect(),
        BTreeMap::new(),
        true,
        None,
        None,
    )
}

/// Compilation `name` of module `module`.
pub(crate) fn compilation(module: &str, name: &str) -> CompilationId {
    CompilationId {
        module: module.into(),
        name: name.into(),
    }
}

/// Shared artifacts that hold nothing and keep nothing.
pub(crate) struct NoArtifacts;

impl SharedArtifacts for NoArtifacts {
    fn item_tree(&self, _: bool) -> Option<Arc<dyn Any + Send + Sync>> {
        None
    }
    fn set_item_tree(&self, _: bool, _: Arc<dyn Any + Send + Sync>) {}
    fn word_filter(&self) -> Option<Arc<dyn Any + Send + Sync>> {
        None
    }
    fn set_word_filter(&self, _: Arc<dyn Any + Send + Sync>) {}
}
