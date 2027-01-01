// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fixture-level extension and diagnostics configuration for [`crate::GoldWriter`].

use std::collections::{BTreeMap, BTreeSet};

use vlie_salsa::TestDb;

use crate::header::{FixtureHeader, HeaderError};

/// Applies `//! processors:`, `//! enable:`, `//! disable:` and the path lint
/// headers from `header` to `db`.
pub(crate) fn apply_fixture_config(
    db: &mut TestDb,
    header: &FixtureHeader,
) -> Result<(), HeaderError> {
    // `processors:` enables each named bundled plugin, as a build that
    // runs its processor does (ADR-0686).
    if !header.processors.is_empty() {
        let sources = vlie_extension_starlark::StarlarkHost::bundled_sources();
        let enable = header
            .processors
            .iter()
            .map(smol_str::SmolStr::new)
            .collect();
        let host =
            vlie_extension_starlark::StarlarkHost::from_sources(&sources).map_err(|error| {
                HeaderError {
                    line: 1,
                    message: error.to_string(),
                }
            })?;
        db.db_mut()
            .set_extension_host(std::sync::Arc::new(host), enable, Default::default());
    }
    // `enable:` and `disable:` set rules, as a `.vlie.toml` does.
    let path_lints = header.path_lints();
    if !header.enable.is_empty() || !header.disable.is_empty() || !path_lints.is_empty() {
        let disabled: BTreeSet<String> = header
            .disable
            .iter()
            .map(|kind| kind.code().to_string())
            .collect();
        let overrides: BTreeMap<String, vlie_diagnostics::Severity> = header
            .enable
            .iter()
            .map(|kind| (kind.code().to_string(), kind.default_severity()))
            .collect();
        let config = vlie_salsa::DiagnosticsConfig::builder(
            disabled,
            Default::default(),
            overrides,
            Default::default(),
            true,
            None,
            None,
        )
        .path_lints(path_lints)
        .new(db.db());
        db.db_mut().set_diagnostics_config(config);
    }
    Ok(())
}
