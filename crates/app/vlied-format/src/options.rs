// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The formatter options of a file (`REQ-8872`, `SPC-0770`).

use std::path::Path;

use vlie_core::Language;
use vlie_formatter::FormatOptions;
use vlie_formatter::imports::ImportLayout;
use vlie_sync_dispatch::{FormatConfigs, FormatOverrides, FormatSection, FormatSettings};

use super::FmtError;

/// Resolves the formatter options from the selected configuration and
/// the file's `.editorconfig` (`REQ-8872`, `REQ-8853`).
pub fn options_for(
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
/// such as the quickfix code actions of `vlie check`. A malformed configuration is
/// logged and its format settings are ignored for that file, as in the
/// language server, so a check still reports.
pub fn options_or_default(
    configs: &FormatConfigs,
    path: &Path,
    language: Language,
) -> FormatOptions {
    options_for(configs, path, language).unwrap_or_else(|error| {
        let config = configs.config_path_for(path);
        tracing::warn!(target: "vlied_engine::fmt::options", %error, config = %config.as_deref().unwrap_or(path).display(), "laying out fixes without the malformed configuration");
        let settings = FormatSection::default().resolve(language, path, FormatOverrides::default());
        options_of(settings)
    })
}

/// The formatter options a file's resolved settings give.
fn options_of(settings: FormatSettings) -> FormatOptions {
    FormatOptions {
        trim_trailing_whitespace: settings.trim_trailing_whitespace,
        insert_final_newline: settings.insert_final_newline,
        trim_final_newlines: settings.trim_final_newlines,
        ..FormatOptions::new(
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
}
