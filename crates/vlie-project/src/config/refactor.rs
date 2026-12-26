// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde::Deserialize;

/// The `[refactor]` table.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct RefactorSection {
    /// The `[refactor.rename]` table.
    #[serde(default)]
    pub rename: RenameSection,
}

/// The optional overrides in `[refactor.rename]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct RenameSection {
    /// Whether to include Java accessors.
    pub rename_accessors: Option<bool>,
    /// Whether to include strings and comments.
    pub rename_in_strings_and_comments: Option<bool>,
}

impl RenameSection {
    /// Resolve missing settings to their built-in defaults.
    pub fn options(&self) -> vlie_common::config_defaults::RenameOptions {
        let defaults = vlie_common::config_defaults::RenameOptions::default();
        vlie_common::config_defaults::RenameOptions {
            rename_accessors: self.rename_accessors.unwrap_or(defaults.rename_accessors),
            rename_in_strings_and_comments: self
                .rename_in_strings_and_comments
                .unwrap_or(defaults.rename_in_strings_and_comments),
        }
    }
}
