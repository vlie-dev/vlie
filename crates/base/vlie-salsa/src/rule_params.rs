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

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::Arc;

    use salsa::Setter as _;
    use smol_str::SmolStr;
    use vlie_core::Language;
    use vlie_diagnostics::{DiagnosticKind, RuleParamValue};

    use super::{rule_params, rule_params_for_code};
    use crate::{Db, DiagnosticsConfig, SourceFile, TestDb, check_enabled};

    #[salsa::tracked(returns(clone))]
    fn probe_builtin_check_and_params(db: &dyn Db, source: SourceFile) -> Option<SmolStr> {
        let file = source.file_id(db);
        if !check_enabled(db, file, DiagnosticKind::UnusedImport) {
            return None;
        }
        rule_params(db, file, DiagnosticKind::UnusedImport)
            .get_str("pattern")
            .map(SmolStr::from)
    }

    #[salsa::tracked(returns(copy))]
    fn probe_check_without_params(db: &dyn Db, source: SourceFile) -> bool {
        check_enabled(db, source.file_id(db), DiagnosticKind::UnusedImport)
    }

    #[salsa::tracked(returns(clone))]
    fn probe_param_only_pattern(db: &dyn Db, source: SourceFile) -> Option<SmolStr> {
        rule_params(db, source.file_id(db), DiagnosticKind::UnusedImport)
            .get_str("pattern")
            .map(SmolStr::from)
    }

    #[salsa::tracked(returns(copy))]
    fn probe_other_rule_max(db: &dyn Db, source: SourceFile) -> Option<i64> {
        let file = source.file_id(db);
        if !check_enabled(db, file, DiagnosticKind::UnusedImport) {
            return None;
        }
        rule_params_for_code(db, file, "J60998").get_int("max")
    }

    #[test]
    fn rule_params_accessor_reads_configured_value_and_isolates_invalidation() {
        let logs = Arc::new(parking_lot::Mutex::new(Some(Vec::new())));
        let mut db = TestDb::with_logs(Arc::clone(&logs));
        let (source, file_id) = db.add_file_at("/workspace/A.java", "class A {}", Language::Java);

        // No configuration installed yet: returns empty parameters.
        assert!(rule_params_for_code(db.db(), file_id, "J60998").is_empty());
        assert_eq!(probe_builtin_check_and_params(db.db(), source), None);
        assert!(probe_check_without_params(db.db(), source));

        let initial_params = BTreeMap::from([
            (
                SmolStr::new(DiagnosticKind::UnusedImport.code()),
                BTreeMap::from([
                    (
                        SmolStr::new("pattern"),
                        RuleParamValue::String("^[A-Z][a-zA-Z0-9]*$".into()),
                    ),
                    (SmolStr::new("strict"), RuleParamValue::Bool(true)),
                    (
                        SmolStr::new("order"),
                        RuleParamValue::List(vec!["public".into(), "static".into()].into()),
                    ),
                ]),
            ),
            (
                SmolStr::new("J60998"),
                BTreeMap::from([(SmolStr::new("max"), RuleParamValue::Int(120))]),
            ),
        ]);
        let config = DiagnosticsConfig::builder(
            BTreeSet::new(),
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            true,
            None,
            None,
        )
        .rule_params(initial_params.clone())
        .new(db.db());
        db.db_mut().set_diagnostics_config(config);

        assert_eq!(
            probe_builtin_check_and_params(db.db(), source).as_deref(),
            Some("^[A-Z][a-zA-Z0-9]*$")
        );
        assert_eq!(
            probe_param_only_pattern(db.db(), source).as_deref(),
            Some("^[A-Z][a-zA-Z0-9]*$")
        );
        assert!(probe_check_without_params(db.db(), source));
        assert_eq!(probe_other_rule_max(db.db(), source), Some(120));

        let direct = rule_params(db.db(), file_id, DiagnosticKind::UnusedImport);
        assert_eq!(direct.get_bool("strict"), Some(true));
        assert_eq!(
            direct.get_list("order"),
            Some(&[SmolStr::new("public"), SmolStr::new("static")][..])
        );

        // Changing another rule's parameter in place must not re-execute either
        // the check reading UnusedImport's parameters or the check reading none.
        let mut updated_other = initial_params;
        updated_other.insert(
            SmolStr::new("J60998"),
            BTreeMap::from([(SmolStr::new("max"), RuleParamValue::Int(80))]),
        );
        config
            .set_rule_params(db.db_mut())
            .to(updated_other.clone());

        *logs.lock() = Some(Vec::new());
        assert_eq!(
            probe_builtin_check_and_params(db.db(), source).as_deref(),
            Some("^[A-Z][a-zA-Z0-9]*$")
        );
        assert!(probe_check_without_params(db.db(), source));
        let ran = logs.lock().take().unwrap();
        assert!(
            !ran.iter()
                .any(|event| event.contains("probe_builtin_check_and_params")
                    || event.contains("probe_check_without_params")),
            "changing J60998 must not re-execute unrelated checks: {ran:?}"
        );
        assert_eq!(probe_other_rule_max(db.db(), source), Some(80));

        // Replacing the DiagnosticsConfig handle (as live reload does when a
        // severity setting also changes) still backdates folder_rule_params
        // for a parameter-only probe whose own rule parameters did not change.
        let mut reloaded_other = updated_other;
        reloaded_other.insert(
            SmolStr::new("J60998"),
            BTreeMap::from([(SmolStr::new("max"), RuleParamValue::Int(100))]),
        );
        let reloaded_config = DiagnosticsConfig::builder(
            BTreeSet::new(),
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            true,
            None,
            None,
        )
        .rule_params(reloaded_other.clone())
        .new(db.db());
        db.db_mut().set_diagnostics_config(reloaded_config);

        *logs.lock() = Some(Vec::new());
        assert_eq!(
            probe_param_only_pattern(db.db(), source).as_deref(),
            Some("^[A-Z][a-zA-Z0-9]*$")
        );
        let ran = logs.lock().take().unwrap();
        assert!(
            !ran.iter()
                .any(|event| event.contains("probe_param_only_pattern")),
            "replacing DiagnosticsConfig with only J60998 changed must not re-execute UnusedImport's parameter-only probe: {ran:?}"
        );
        assert_eq!(probe_other_rule_max(db.db(), source), Some(100));
        // Re-warm probes on the replaced handle before testing in-place self mutation.
        assert_eq!(
            probe_builtin_check_and_params(db.db(), source).as_deref(),
            Some("^[A-Z][a-zA-Z0-9]*$")
        );
        assert!(probe_check_without_params(db.db(), source));

        // Changing UnusedImport's own parameter re-executes only its probe,
        // leaving the check that reads no parameters untouched.
        let mut updated_self = reloaded_other;
        updated_self.insert(
            SmolStr::new(DiagnosticKind::UnusedImport.code()),
            BTreeMap::from([(
                SmolStr::new("pattern"),
                RuleParamValue::String("^[A-Z_]+$".into()),
            )]),
        );
        reloaded_config
            .set_rule_params(db.db_mut())
            .to(updated_self);

        *logs.lock() = Some(Vec::new());
        assert_eq!(
            probe_builtin_check_and_params(db.db(), source).as_deref(),
            Some("^[A-Z_]+$")
        );
        assert!(probe_check_without_params(db.db(), source));
        let ran = logs.lock().take().unwrap();
        assert!(
            ran.iter()
                .any(|event| event.contains("probe_builtin_check_and_params")),
            "changing UnusedImport's parameter must re-execute its probe: {ran:?}"
        );
        assert!(
            !ran.iter()
                .any(|event| event.contains("probe_check_without_params")),
            "changing a parameter must not re-execute a check that reads no parameters: {ran:?}"
        );
    }

    #[test]
    fn rule_params_accessor_respects_workspace_folder_selection() {
        let mut db = TestDb::new();
        let (file_a, id_a) = db.add_file_at("/ws/a/A.java", "class A {}", Language::Java);
        let (file_b, id_b) = db.add_file_at("/ws/b/B.java", "class B {}", Language::Java);
        let cfg_a = DiagnosticsConfig::builder(
            BTreeSet::new(),
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            true,
            None,
            None,
        )
        .rule_params(BTreeMap::from([(
            SmolStr::new(DiagnosticKind::UnusedImport.code()),
            BTreeMap::from([(SmolStr::new("pattern"), RuleParamValue::String("^A".into()))]),
        )]))
        .new(db.db());
        let cfg_b = DiagnosticsConfig::builder(
            BTreeSet::new(),
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            true,
            None,
            None,
        )
        .rule_params(BTreeMap::from([(
            SmolStr::new(DiagnosticKind::UnusedImport.code()),
            BTreeMap::from([(SmolStr::new("pattern"), RuleParamValue::String("^B".into()))]),
        )]))
        .new(db.db());
        db.db_mut().set_diagnostics_configs(vec![
            (SmolStr::new("/ws/a"), cfg_a),
            (SmolStr::new("/ws/b"), cfg_b),
        ]);

        assert_eq!(
            probe_builtin_check_and_params(db.db(), file_a).as_deref(),
            Some("^A")
        );
        assert_eq!(
            probe_builtin_check_and_params(db.db(), file_b).as_deref(),
            Some("^B")
        );
        assert_eq!(
            rule_params(db.db(), id_a, DiagnosticKind::UnusedImport).get_str("pattern"),
            Some("^A")
        );
        assert_eq!(
            rule_params(db.db(), id_b, DiagnosticKind::UnusedImport).get_str("pattern"),
            Some("^B")
        );

        // Wrong-type getters return None, and an unregistered FileId falls back
        // to folder 0.
        let params_a = rule_params(db.db(), id_a, DiagnosticKind::UnusedImport);
        assert_eq!(params_a.get_int("pattern"), None);
        assert_eq!(params_a.get_bool("pattern"), None);
        assert_eq!(params_a.get_list("pattern"), None);
        assert_eq!(
            rule_params(
                db.db(),
                vlie_core::FileId::new(999),
                DiagnosticKind::UnusedImport
            )
            .get_str("pattern"),
            Some("^A")
        );
    }
}
