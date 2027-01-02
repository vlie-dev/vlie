// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fixture-level extension and diagnostics configuration for [`crate::GoldWriter`].

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

use vlie_extension_starlark::StarlarkHost;
use vlie_test_mocks::TestDb;

use crate::header::{FixtureHeader, HeaderError};

/// Shares the immutable compiled bundled plugins across gold fixtures.
pub(crate) fn bundled_host() -> Result<&'static Arc<StarlarkHost>, &'static str> {
    static HOST: OnceLock<Result<Arc<StarlarkHost>, String>> = OnceLock::new();
    HOST.get_or_init(|| {
        let mut host = StarlarkHost::default();
        for source in StarlarkHost::bundled_sources() {
            host.load_source(&source)
                .map_err(|error| error.to_string())?;
        }
        Ok(Arc::new(host))
    })
    .as_ref()
    .map_err(String::as_str)
}

/// Applies `//! processors:`, `//! enable:`, `//! disable:` and the path lint
/// headers from `header` to `db`.
pub(crate) fn apply_fixture_config(
    db: &mut TestDb,
    header: &FixtureHeader,
) -> Result<(), HeaderError> {
    // `processors:` enables each named bundled plugin, as a build that
    // runs its processor does (ADR-0686).
    if !header.processors.is_empty() {
        let enable = header
            .processors
            .iter()
            .map(smol_str::SmolStr::new)
            .collect();
        let host = bundled_host().map_err(|message| HeaderError {
            line: 1,
            message: message.to_owned(),
        })?;
        db.db_mut()
            .set_extension_host(host.clone(), enable, Default::default());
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
