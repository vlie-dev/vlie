// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The formatter options of a file (`REQ-8872`, `SPC-0770`).

use std::path::Path;

use vlie_common::Language;
use vlie_formatter::FormatOptions;
use vlie_formatter::imports::ImportLayout;
use vlie_project::{FormatConfigs, FormatOverrides, FormatSection, FormatSettings};

use super::FmtError;

/// Resolves the formatter options of a file from its nearest `.vlie.toml`
/// and `.editorconfig`, as the language server does (`REQ-8872`).
pub(crate) fn options_for(
    configs: &FormatConfigs,
    path: &Path,
    language: Language,
) -> Result<FormatOptions, FmtError> {
    let settings = configs
        .resolve(language, path, FormatOverrides::default())
        .map_err(FmtError::Config)?;
    Ok(options_of(settings))
}

/// The formatter options of a file for output that isn't a formatting run,
/// such as the quick fixes of `vlie check`. A malformed `.vlie.toml` is
/// logged and its format settings are ignored for that file, as in the
/// language server, so a check still reports.
pub(crate) fn options_or_default(
    configs: &FormatConfigs,
    path: &Path,
    language: Language,
) -> FormatOptions {
    options_for(configs, path, language).unwrap_or_else(|error| {
        tracing::warn!(%error, "laying out fixes without the malformed .vlie.toml");
        let settings = FormatSection::default().resolve(language, path, FormatOverrides::default());
        options_of(settings)
    })
}

/// The formatter options a file's resolved settings give.
fn options_of(settings: FormatSettings) -> FormatOptions {
    FormatOptions::new(
        settings.indent_style,
        settings.indent_width,
        settings.line_width,
    )
    .with_imports(
        ImportLayout::new(settings.static_imports, settings.alias_imports).with_thresholds(
            settings.on_demand_threshold,
            settings.static_on_demand_threshold,
        ),
    )
}
