// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Per-rule parameter lookup and Salsa invalidation firewall.
//!
//! [`rule_params`] and [`rule_params_for_code`] route lookups through the
//! tracked per-rule `folder_rule_params` projection so changing one rule's
//! parameters does not re-execute checks reading another rule's parameters.

use std::collections::BTreeMap;
use std::sync::Arc;

use smol_str::SmolStr;
use vlie_core::FileId;
use vlie_diagnostics::{DiagnosticKind, RuleParamValue};

use crate::{Db, DiagnosticsConfig, Name, source_diagnostics_config_index};

/// Configured per-rule parameters for one diagnostic rule.
///
/// Allocates nothing when a rule has no configured parameters and shares the
/// map behind an [`Arc`] otherwise so reading it from a Salsa query is a
/// cheap clone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RuleParams(Option<Arc<BTreeMap<SmolStr, RuleParamValue>>>);

impl RuleParams {
    fn from_config(config: DiagnosticsConfig, db: &dyn Db, code: &str) -> Self {
        match config.rule_params(db).get(code) {
            Some(params) if !params.is_empty() => Self(Some(Arc::new(params.clone()))),
            _ => Self(None),
        }
    }

    /// Returns the configured value for parameter `name`, if set.
    pub fn get(&self, name: &str) -> Option<&RuleParamValue> {
        self.0.as_deref()?.get(name)
    }

    /// Returns the configured boolean for parameter `name`, if set as a boolean.
    pub fn get_bool(&self, name: &str) -> Option<bool> {
        self.get(name)?.as_bool()
    }

    /// Returns the configured integer for parameter `name`, if set as an integer.
    pub fn get_int(&self, name: &str) -> Option<i64> {
        self.get(name)?.as_int()
    }

    /// Returns the configured string for parameter `name`, if set as a string.
    pub fn get_str(&self, name: &str) -> Option<&str> {
        self.get(name)?.as_str()
    }

    /// Returns the configured string list for parameter `name`, if set as a list.
    pub fn get_list(&self, name: &str) -> Option<&[SmolStr]> {
        self.get(name)?.as_list()
    }

    /// Returns `true` when no parameters are configured for this rule.
    pub fn is_empty(&self) -> bool {
        self.0.as_deref().is_none_or(BTreeMap::is_empty)
    }
}

/// Configured per-rule parameters for `kind` in `file`.
///
/// Reads through a per-rule tracked query so changing another rule's
/// parameters in place does not invalidate checks that read `kind`'s
/// parameters. Returns an empty [`RuleParams`] when no parameters are set for
/// `kind`.
pub fn rule_params(db: &dyn Db, file: FileId, kind: DiagnosticKind) -> RuleParams {
    rule_params_for_code(db, file, kind.code())
}

/// Configured per-rule parameters for the rule identified by `code` in `file`.
///
/// Built-in checks call [`rule_params`] with their
/// [`vlie_diagnostics::DiagnosticKind`]; extension rules call this directly with
/// their rule code.
pub fn rule_params_for_code(db: &dyn Db, file: FileId, code: &str) -> RuleParams {
    let code = Name::new(db, SmolStr::new(code));
    let folder_index = match db.lookup_file(file) {
        Some(source) => match source_diagnostics_config_index(db, source) {
            Some(index) => index,
            None => return RuleParams::default(),
        },
        None => 0,
    };
    folder_rule_params(db, code, folder_index)
}

#[salsa::tracked(returns(clone))]
fn folder_rule_params<'db>(db: &'db dyn Db, code: Name<'db>, folder_index: usize) -> RuleParams {
    let Some((_, config)) = db.diagnostics_configs().get(folder_index) else {
        return RuleParams::default();
    };
    RuleParams::from_config(*config, db, code.text(db).as_str())
}
